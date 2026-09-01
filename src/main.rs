mod audio;
mod autostart;
mod config;
mod dsp;
mod params;
mod tray;
mod ui;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::glib;


/// Kept alive for the lifetime of the process: dropping either would tear down
/// the PipeWire nodes or the tray icon.
struct Running {
    _engine: Rc<audio::Engine>,
    _tray: Option<tray::Handle>,
}

fn main() -> glib::ExitCode {
    let config = Rc::new(RefCell::new(config::Config::load()));
    let params = Arc::new(params::Params::new(&config.borrow().settings));
    let meters = Arc::new(params::Meters::default());
    let requests = Arc::new(tray::Requests::default());

    // Autostart launches us with --hidden so login does not throw a window at you.
    let start_hidden = Cell::new(std::env::args().any(|arg| arg == "--hidden"));

    let app = adw::Application::builder()
        .application_id(tray::APP_ID)
        .build();

    // GtkApplication already keeps this a single instance; building the engine
    // inside `activate` rather than in `main` is what stops a second launch from
    // publishing a second set of PipeWire nodes before it hands over to the first.
    let running: RefCell<Option<Running>> = RefCell::new(None);

    app.connect_activate(move |app| {
        if let Some(window) = app.windows().first() {
            window.present();
            return;
        }

        let engine = match audio::Engine::start(
            params.clone(),
            meters.clone(),
            config.borrow().capture_target.clone(),
        ) {
            Ok(engine) => Rc::new(engine),
            Err(e) => {
                eprintln!("vocalis: cannot reach PipeWire: {e:#}");
                app.quit();
                return;
            }
        };

        let tray = tray::spawn(params.clone(), requests.clone());

        let window = ui::build_window(
            app,
            params.clone(),
            meters.clone(),
            engine.clone(),
            config.clone(),
            requests.clone(),
        );
        if start_hidden.replace(false) {
            window.set_visible(false);
        } else {
            window.present();
        }

        *running.borrow_mut() = Some(Running { _engine: engine, _tray: tray });
    });

    // GTK would choke on --hidden; we read the flag ourselves above.
    app.run_with_args::<&str>(&[])
}
