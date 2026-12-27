// No console window behind the app on Windows.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod appimage;
mod audio;
mod autostart;
mod cli;
mod config;
mod denoise;
mod desktop_colors;
mod dsp;
mod font_size;
mod instance;
mod layout;
mod params;
mod resample;
mod themes;
mod tray;
mod ui;
mod update;
mod user_presets;

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, QuitMode};

use instance::Instance;
use params::Atomizable;

/// Everything that outlives the window: closing it only drops the view, the
/// processing carries on from here.
pub struct Shared {
    pub params: Arc<params::Params>,
    pub meters: Arc<params::Meters>,
    pub engine: audio::Engine,
    pub config: RefCell<config::Config>,
    pub update: update::Shared,
    /// Where the user's own presets live.
    pub presets_dir: std::path::PathBuf,
}

impl Shared {
    /// The configuration as it stands, knobs included.
    fn current_config(&self) -> config::Config {
        let mut config = self.config.borrow_mut();
        config.settings = self.params.snapshot();
        config.clone()
    }

    fn save(&self) {
        self.current_config().save();
    }
}

fn main() -> ExitCode {
    // Autostart launches us with --hidden so login does not throw a window at you.
    let start_hidden = match cli::parse(std::env::args().skip(1)) {
        Ok(cli::Action::Start { hidden }) => hidden,
        Ok(cli::Action::Send(command)) => return send(&command),
        Ok(cli::Action::Help) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(e) => return fail(&format!("{e}\n\n{}", cli::USAGE)),
    };

    let instance = match Instance::claim(&config::dir()) {
        Ok(Some(instance)) => instance,
        Ok(None) if start_hidden => return ExitCode::SUCCESS,
        Ok(None) => {
            return match instance::request_show(&config::dir()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(&format!("already running, but cannot reach it: {e}")),
            };
        }
        Err(e) => return fail(&format!("cannot use {}: {e}", config::dir().display())),
    };

    let config = config::Config::load();
    let params = Arc::new(params::Params::new(&config.settings));
    let meters = Arc::new(params::Meters::default());
    let engine = match audio::Engine::start(params.clone(), meters.clone(), config.capture_target.clone()) {
        Ok(engine) => engine,
        Err(e) => return fail(&format!("cannot start the audio engine: {e:#}")),
    };
    let shared = Rc::new(Shared {
        params,
        meters,
        engine,
        config: RefCell::new(config),
        update: update::watch(),
        presets_dir: config::dir().join("presets"),
    });

    let app = gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit);
    // Clicking the Dock icon while the window is closed. macOS only.
    app.on_reopen({
        let shared = shared.clone();
        move |cx| ui::show(&shared, cx)
    });
    app.run(move |cx| {
            gpui_kit::init(cx);
            desktop_colors::watch(cx);
            cx.on_window_closed({
                let shared = shared.clone();
                move |_, _| shared.save()
            })
            .detach();
            if !start_hidden {
                ui::show(&shared, cx);
            }
            watch_requests(shared, instance, cx);
        });
    ExitCode::SUCCESS
}

/// Passes a command on to the running copy.
fn send(command: &cli::Command) -> ExitCode {
    let dir = config::dir();
    match Instance::claim(&dir) {
        // Getting the lock means nobody else holds it.
        Ok(Some(_)) => return fail("Vocalis is not running"),
        Ok(None) => {}
        Err(e) => return fail(&format!("cannot use {}: {e}", dir.display())),
    }
    if let Err(e) = command.check(&dir.join("presets")) {
        return fail(&e);
    }
    match instance::send(&dir, &command.to_line()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&format!("cannot reach the running Vocalis: {e}")),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("vocalis: {message}");
    ExitCode::FAILURE
}

/// The tray and second launches live outside the UI thread; they leave a request
/// behind and this picks it up, whether or not a window is open.
fn watch_requests(shared: Rc<Shared>, instance: Instance, cx: &mut App) {
    let requests = Arc::new(tray::Requests::default());
    let tray = tray::spawn(shared.params.clone(), requests.clone(), shared.presets_dir.clone());
    let mut monitor_on = <bool as Atomizable>::get(&shared.params.monitor_on);

    let mut autosave = config::Autosave::new(&shared.current_config());
    let mut ticks = 0u32;

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;

            // Also what keeps the icon alive: dropping the handle removes it.
            if let Some(tray) = &tray {
                tray.sync();
            }

            for line in instance.take_commands() {
                if let Some(command) = cli::Command::from_line(&line) {
                    command.run(&shared.params, &shared.presets_dir);
                }
            }

            let wanted = <bool as Atomizable>::get(&shared.params.monitor_on);
            if wanted != monitor_on {
                shared.engine.set_monitor(wanted);
                monitor_on = wanted;
            }
            // Once a second: often enough to lose nothing that matters, and a
            // slider being dragged does not write on every step.
            ticks = ticks.wrapping_add(1);
            if ticks % 20 == 0 {
                autosave.check(&shared.current_config());
            }
            if requests.take_show() || instance.take_show_request() {
                cx.update(|cx| ui::show(&shared, cx));
            }
            // The new version is in place and starts once this one is gone.
            let updated = shared.update.lock().is_ok_and(|state| *state == update::State::Done);
            if requests.take_quit() || updated {
                shared.save();
                cx.update(|cx| cx.quit());
                return;
            }
        }
    })
    .detach();
}
