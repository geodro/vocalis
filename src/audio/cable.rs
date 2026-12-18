//! Windows and macOS engine. One thread owns the streams: the real microphone in,
//! the virtual cable out, and the headphones when monitoring. Every couple of
//! seconds it compares what should be open with what is, which covers unplugged
//! devices, a changed system default and a cable installed while we run.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, Stream};
use ringbuf::traits::{Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use super::resample::Resampler;
use super::{DeviceInfo, Playout, RING_SAMPLES};
use crate::dsp::{db_to_lin, Chain};
use crate::params::{Atomizable, Meters, Params};

const RESCAN: Duration = Duration::from_secs(2);

pub struct Cable {
    pub product: &'static str,
    pub url: &'static str,
    /// Part of the name of the side we play into.
    playback: &'static str,
    /// Part of the name of the side other apps record from.
    recording: &'static str,
}

#[cfg(target_os = "windows")]
pub const CABLE: Cable = Cable {
    product: "VB-CABLE",
    url: "https://vb-audio.com/Cable/",
    playback: "CABLE Input",
    recording: "CABLE Output",
};
#[cfg(target_os = "macos")]
pub const CABLE: Cable = Cable {
    product: "BlackHole",
    url: "https://existential.audio/blackhole/",
    playback: "BlackHole",
    recording: "BlackHole",
};

enum Cmd {
    SetCaptureTarget(Option<String>),
    SetMonitor(bool),
    Quit,
}

#[derive(Default)]
struct Status {
    devices: Vec<DeviceInfo>,
    published_as: Option<String>,
}

pub struct Engine {
    sender: Sender<Cmd>,
    status: Arc<Mutex<Status>>,
    handle: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(params: Arc<Params>, meters: Arc<Meters>, capture_target: Option<String>) -> Result<Self> {
        let (sender, receiver) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let worker = Worker {
            target: capture_target,
            monitor_on: <bool as Atomizable>::get(&params.monitor_on),
            params,
            meters,
            status: status.clone(),
            open: None,
            last_error: String::new(),
        };
        let handle = std::thread::Builder::new()
            .name("vocalis-audio".into())
            .spawn(move || worker.run(receiver))?;
        Ok(Self { sender, status, handle: Some(handle) })
    }

    /// An engine with no audio behind it, so UI tests never touch a live session.
    #[cfg(test)]
    pub fn disconnected(devices: Vec<DeviceInfo>) -> Self {
        let status = Status { devices, published_as: None };
        Self { sender: channel().0, status: Arc::new(Mutex::new(status)), handle: None }
    }

    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.status.lock().map(|s| s.devices.clone()).unwrap_or_default()
    }

    /// The microphone other apps should pick; `None` until a cable is installed.
    pub fn published_as(&self) -> Option<String> {
        self.status.lock().ok().and_then(|s| s.published_as.clone())
    }

    pub fn set_capture_target(&self, target: Option<String>) {
        let _ = self.sender.send(Cmd::SetCaptureTarget(target));
    }

    pub fn set_monitor(&self, on: bool) {
        let _ = self.sender.send(Cmd::SetMonitor(on));
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.sender.send(Cmd::Quit);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// The devices that should be in use right now.
struct Plan {
    microphone: Device,
    cable: Option<Device>,
    monitor: Option<Device>,
}

impl Plan {
    fn key(&self) -> [Option<String>; 3] {
        [Some(&self.microphone), self.cable.as_ref(), self.monitor.as_ref()].map(|d| d.and_then(id_of))
    }
}

struct Open {
    key: [Option<String>; 3],
    broken: Arc<AtomicBool>,
    _streams: Vec<Stream>,
}

struct Worker {
    params: Arc<Params>,
    meters: Arc<Meters>,
    status: Arc<Mutex<Status>>,
    target: Option<String>,
    monitor_on: bool,
    open: Option<Open>,
    last_error: String,
}

impl Worker {
    fn run(mut self, receiver: Receiver<Cmd>) {
        loop {
            if let Err(e) = self.refresh() {
                self.report(format!("{e:#}"));
            }
            match receiver.recv_timeout(RESCAN) {
                Ok(Cmd::SetCaptureTarget(target)) => self.target = target,
                Ok(Cmd::SetMonitor(on)) => self.monitor_on = on,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// The same failure comes back on every rescan; once is enough.
    fn report(&mut self, error: String) {
        if error != self.last_error {
            eprintln!("vocalis: audio: {error}");
            self.last_error = error;
        }
    }

    fn refresh(&mut self) -> Result<()> {
        let host = cpal::default_host();
        let inputs: Vec<Device> = host.input_devices()?.collect();
        let cable = host.output_devices()?.find(|d| name_of(d).contains(CABLE.playback));

        if let Ok(mut status) = self.status.lock() {
            status.devices = microphones(&inputs);
            status.published_as = cable
                .as_ref()
                .and_then(|_| inputs.iter().map(name_of).find(|name| name.contains(CABLE.recording)));
        }

        let Some(microphone) = self.pick_microphone(&host, inputs) else {
            self.open = None;
            return Ok(());
        };
        let monitor = self
            .monitor_on
            .then(|| host.default_output_device())
            .flatten()
            .filter(|device| !name_of(device).contains(CABLE.playback));
        let plan = Plan { microphone, cable, monitor };

        let key = plan.key();
        if self.open.as_ref().is_some_and(|open| open.key == key && !open.broken.load(Ordering::Relaxed)) {
            return Ok(());
        }
        // Closed first: some devices cannot be opened twice.
        self.open = None;
        self.open = Some(self.open_streams(plan, key)?);
        self.last_error.clear();
        Ok(())
    }

    /// A chosen microphone that is unplugged gives silence rather than quietly
    /// switching to another one.
    fn pick_microphone(&self, host: &cpal::Host, inputs: Vec<Device>) -> Option<Device> {
        if let Some(target) = &self.target {
            return inputs.into_iter().find(|d| id_of(d).as_ref() == Some(target));
        }
        // The cable is a tempting system default, since that makes every app use us.
        // Listening to it ourselves would be a feedback loop.
        host.default_input_device()
            .filter(|d| !is_cable(d))
            .or_else(|| inputs.into_iter().find(|d| !is_cable(d)))
    }

    fn open_streams(&self, plan: Plan, key: [Option<String>; 3]) -> Result<Open> {
        let broken = Arc::new(AtomicBool::new(false));
        let block = Arc::new(AtomicUsize::new(0));
        let rate = plan.microphone.default_input_config()?.sample_rate();

        let mut feeds = Vec::new();
        let mut streams = Vec::new();
        let outputs = [(plan.cable, false), (plan.monitor, true)];
        for (device, is_monitor) in outputs {
            let Some(device) = device else { continue };
            let (feed, samples) = HeapRb::<f32>::new(RING_SAMPLES).split();
            let gain = is_monitor.then(|| self.params.clone());
            let stream = output_stream(&device, rate, samples, block.clone(), gain, broken.clone())
                .with_context(|| format!("cannot play to {}", name_of(&device)))?;
            feeds.push(feed);
            streams.push(stream);
        }
        streams.push(
            self.capture_stream(&plan.microphone, feeds, block, broken.clone())
                .with_context(|| format!("cannot open {}", name_of(&plan.microphone)))?,
        );
        for stream in &streams {
            stream.play()?;
        }
        Ok(Open { key, broken, _streams: streams })
    }

    fn capture_stream(
        &self,
        device: &Device,
        mut feeds: Vec<HeapProd<f32>>,
        block: Arc<AtomicUsize>,
        broken: Arc<AtomicBool>,
    ) -> Result<Stream> {
        let config = device.default_input_config()?.config();
        let channels = config.channels as usize;
        let mut chain = Chain::new(config.sample_rate as f32);
        let (params, meters) = (self.params.clone(), self.meters.clone());
        let mut mono = Vec::with_capacity(8192);
        let stream = device.build_input_stream(
            config,
            move |data: &[f32], _: &_| {
                mono.clear();
                mono.extend(data.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
                block.store(mono.len(), Ordering::Relaxed);
                chain.process(&mut mono, &params.snapshot(), &meters);
                for feed in &mut feeds {
                    feed.push_slice(&mono);
                }
            },
            on_error(broken),
            None,
        )?;
        Ok(stream)
    }
}

/// `monitor` carries the parameters when this is the headphones, whose level the
/// user sets separately.
fn output_stream(
    device: &Device,
    input_rate: u32,
    mut samples: HeapCons<f32>,
    block: Arc<AtomicUsize>,
    monitor: Option<Arc<Params>>,
    broken: Arc<AtomicBool>,
) -> Result<Stream> {
    let config = device.default_output_config()?.config();
    let channels = config.channels as usize;
    let mut resampler = Resampler::new(input_rate, config.sample_rate);
    let mut playout = Playout::default();
    let mut mono = Vec::with_capacity(8192);
    let stream = device.build_output_stream(
        config,
        move |out: &mut [f32], _: &_| {
            mono.clear();
            mono.resize(out.len() / channels, 0.0);
            resampler.fill(&mut mono, |input| {
                playout.read(&mut samples, block.load(Ordering::Relaxed), input);
            });
            let gain = monitor
                .as_ref()
                .map_or(1.0, |p| db_to_lin(<f32 as Atomizable>::get(&p.monitor_gain_db)));
            for (frame, sample) in out.chunks_exact_mut(channels).zip(&mono) {
                // Surround outputs get the voice in front, not from everywhere.
                for (channel, slot) in frame.iter_mut().enumerate() {
                    *slot = if channel < 2 { sample * gain } else { 0.0 };
                }
            }
        },
        on_error(broken),
        None,
    )?;
    Ok(stream)
}

fn on_error(broken: Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |error| match error.kind() {
        // The stream carries on after these.
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => {}
        _ => {
            eprintln!("vocalis: audio: {error}");
            broken.store(true, Ordering::Relaxed);
        }
    }
}

fn name_of(device: &Device) -> String {
    device.description().map(|d| d.name().to_string()).unwrap_or_default()
}

fn id_of(device: &Device) -> Option<String> {
    device.id().ok().map(|id| id.to_string())
}

fn is_cable(device: &Device) -> bool {
    name_of(device).contains(CABLE.recording)
}

fn microphones(inputs: &[Device]) -> Vec<DeviceInfo> {
    let mut list: Vec<DeviceInfo> = inputs
        .iter()
        .filter(|d| !is_cable(d))
        .filter_map(|d| Some(DeviceInfo { name: id_of(d)?, description: name_of(d) }))
        .collect();
    list.sort_by(|a, b| a.description.cmp(&b.description));
    list
}
