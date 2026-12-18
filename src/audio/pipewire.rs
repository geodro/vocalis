//! PipeWire engine. Runs its own main loop on a dedicated thread and owns three
//! streams: a capture stream on the real microphone, a virtual `Audio/Source`
//! other apps record from, and an optional monitor playback for hearing yourself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::Result;
use pipewire as pw;
use pw::{properties::properties, spa};
use ringbuf::traits::{Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use spa::pod::Pod;

use super::{DeviceInfo, Playout, RING_SAMPLES};
use crate::dsp::{db_to_lin, Chain};
use crate::params::{Meters, Params};

const SOURCE_NODE_NAME: &str = "vocalis_source";
const SOURCE_DESCRIPTION: &str = "Vocalis (processed mic)";
const LINK_GROUP: &str = "vocalis";

enum Cmd {
    SetCaptureTarget(Option<String>),
    SetMonitor(bool),
    Quit,
}

pub struct Engine {
    sender: pw::channel::Sender<Cmd>,
    devices: Arc<Mutex<Vec<DeviceInfo>>>,
    handle: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(
        params: Arc<Params>,
        meters: Arc<Meters>,
        capture_target: Option<String>,
    ) -> Result<Self> {
        let (sender, receiver) = pw::channel::channel::<Cmd>();
        let devices: Arc<Mutex<Vec<DeviceInfo>>> = Arc::new(Mutex::new(Vec::new()));
        let devices_thread = devices.clone();

        let handle = std::thread::Builder::new()
            .name("vocalis-pw".into())
            .spawn(move || {
                if let Err(e) = run(params, meters, devices_thread, capture_target, receiver) {
                    eprintln!("vocalis: audio engine stopped: {e:#}");
                }
            })?;

        Ok(Self { sender, devices, handle: Some(handle) })
    }

    /// An engine with no audio behind it, so UI tests never touch a live session.
    #[cfg(test)]
    pub fn disconnected(devices: Vec<DeviceInfo>) -> Self {
        let (sender, _) = pw::channel::channel::<Cmd>();
        Self { sender, devices: Arc::new(Mutex::new(devices)), handle: None }
    }

    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.devices.lock().map(|d| d.clone()).unwrap_or_default()
    }

    /// The microphone other apps should pick.
    pub fn published_as(&self) -> Option<String> {
        Some(SOURCE_DESCRIPTION.into())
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
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Everything the realtime capture callback touches, shared so the capture stream
/// can be rebuilt on a device change without losing DSP state.
struct CaptureState {
    chain: Chain,
    params: Arc<Params>,
    meters: Arc<Meters>,
    to_source: HeapProd<f32>,
    to_monitor: HeapProd<f32>,
    /// How many samples the microphone delivers at a time.
    block: Arc<AtomicUsize>,
    scratch: Vec<f32>,
}

fn audio_format_pod(channels: u32) -> Vec<u8> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_channels(channels);
    let mut position = [0u32; spa::sys::SPA_AUDIO_MAX_CHANNELS as usize];
    if channels == 1 {
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_MONO;
    } else {
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    }
    info.set_position(position);

    let obj = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(obj))
        .expect("serializing a static audio format cannot fail")
        .0
        .into_inner()
}

fn bytes_to_f32(bytes: &[u8], out: &mut Vec<f32>) {
    out.clear();
    out.extend(
        bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
    );
}

fn run(
    params: Arc<Params>,
    meters: Arc<Meters>,
    devices: Arc<Mutex<Vec<DeviceInfo>>>,
    capture_target: Option<String>,
    receiver: pw::channel::Receiver<Cmd>,
) -> Result<()> {
    pw::init();

    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;
    let registry = core.get_registry_rc()?;

    let source_rb = HeapRb::<f32>::new(RING_SAMPLES);
    let (source_prod, source_cons) = source_rb.split();
    let monitor_rb = HeapRb::<f32>::new(RING_SAMPLES);
    let (monitor_prod, monitor_cons) = monitor_rb.split();

    let capture_block = Arc::new(AtomicUsize::new(0));

    let state = Rc::new(RefCell::new(CaptureState {
        chain: Chain::new(48_000.0),
        params: params.clone(),
        meters,
        to_source: source_prod,
        to_monitor: monitor_prod,
        block: capture_block.clone(),
        scratch: Vec::with_capacity(8192),
    }));

    let _registry_listener = watch_sources(&registry, devices);

    let _source = build_source_stream(&core, source_cons, capture_block.clone())?;
    let monitor = build_monitor_stream(&core, monitor_cons, capture_block.clone(), params.clone())?;
    monitor.0.set_active(params.snapshot().monitor_on)?;

    // Rebuilt from scratch whenever the user picks another microphone -- pw_stream
    // has no way to retarget a live connection.
    let capture: Rc<RefCell<Option<(pw::stream::StreamRc, pw::stream::StreamListener<()>)>>> =
        Rc::new(RefCell::new(None));
    *capture.borrow_mut() = Some(build_capture_stream(&core, state.clone(), capture_target.as_deref())?);

    let loop_ = mainloop.loop_();
    let _receiver = {
        let mainloop = mainloop.clone();
        let core = core.clone();
        let capture = capture.clone();
        let state = state.clone();
        let monitor_stream = monitor.0.clone();
        receiver.attach(loop_, move |cmd| match cmd {
            Cmd::SetCaptureTarget(target) => {
                capture.borrow_mut().take();
                match build_capture_stream(&core, state.clone(), target.as_deref()) {
                    Ok(built) => *capture.borrow_mut() = Some(built),
                    Err(e) => eprintln!("vocalis: cannot open capture device: {e:#}"),
                }
            }
            Cmd::SetMonitor(on) => {
                let _ = monitor_stream.set_active(on);
            }
            Cmd::Quit => mainloop.quit(),
        })
    };

    mainloop.run();
    Ok(())
}

/// Keeps the picker list in sync with the real `Audio/Source` nodes in the graph.
fn watch_sources(
    registry: &pw::registry::RegistryRc,
    devices: Arc<Mutex<Vec<DeviceInfo>>>,
) -> pw::registry::Listener {
    let known: Rc<RefCell<HashMap<u32, DeviceInfo>>> = Rc::new(RefCell::new(HashMap::new()));

    let publish = {
        let devices = devices.clone();
        move |known: &HashMap<u32, DeviceInfo>| {
            let mut list: Vec<DeviceInfo> = known.values().cloned().collect();
            list.sort_by(|a, b| a.description.cmp(&b.description));
            if let Ok(mut guard) = devices.lock() {
                *guard = list;
            }
        }
    };

    let on_add = {
        let known = known.clone();
        let publish = publish.clone();
        move |global: &pw::registry::GlobalObject<&spa::utils::dict::DictRef>| {
            if global.type_ != pw::types::ObjectType::Node {
                return;
            }
            let Some(props) = global.props else { return };
            let class = props.get(*pw::keys::MEDIA_CLASS).unwrap_or_default();
            if class != "Audio/Source" {
                return;
            }
            let Some(name) = props.get(*pw::keys::NODE_NAME) else { return };
            if name == SOURCE_NODE_NAME {
                return;
            }
            let description = props
                .get(*pw::keys::NODE_DESCRIPTION)
                .unwrap_or(name)
                .to_string();
            known
                .borrow_mut()
                .insert(global.id, DeviceInfo { name: name.to_string(), description });
            publish(&known.borrow());
        }
    };

    let on_remove = {
        let known = known.clone();
        move |id: u32| {
            let removed = known.borrow_mut().remove(&id).is_some();
            if removed {
                publish(&known.borrow());
            }
        }
    };

    registry
        .add_listener_local()
        .global(on_add)
        .global_remove(on_remove)
        .register()
}

fn build_capture_stream(
    core: &pw::core::CoreRc,
    state: Rc<RefCell<CaptureState>>,
    target: Option<&str>,
) -> Result<(pw::stream::StreamRc, pw::stream::StreamListener<()>)> {
    let mut props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Production",
        *pw::keys::NODE_NAME => "vocalis_capture",
        *pw::keys::NODE_DESCRIPTION => "Vocalis input",
        *pw::keys::NODE_LINK_GROUP => LINK_GROUP,
    };
    if let Some(target) = target {
        props.insert(*pw::keys::TARGET_OBJECT, target);
    }

    let stream = pw::stream::StreamRc::new(core.clone(), "vocalis-capture", props)?;

    let listener = stream
        .add_local_listener_with_user_data(())
        .param_changed({
            let state = state.clone();
            move |_, _, id, param| {
                let Some(param) = param else { return };
                if id != spa::param::ParamType::Format.as_raw() {
                    return;
                }
                let mut info = spa::param::audio::AudioInfoRaw::new();
                if info.parse(param).is_ok() && info.rate() > 0 {
                    state.borrow_mut().chain.set_rate(info.rate() as f32);
                }
            }
        })
        .process({
            let state = state.clone();
            move |stream, _| {
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                let datas = buffer.datas_mut();
                let Some(data) = datas.first_mut() else { return };
                let size = data.chunk().size() as usize;
                let offset = data.chunk().offset() as usize;
                let Some(bytes) = data.data() else { return };
                let end = (offset + size).min(bytes.len());
                if offset >= end {
                    return;
                }

                let mut st = state.borrow_mut();
                let CaptureState { chain, params, meters, to_source, to_monitor, block, scratch } = &mut *st;

                bytes_to_f32(&bytes[offset..end], scratch);
                block.store(scratch.len(), Ordering::Relaxed);
                let settings = params.snapshot();
                chain.process(scratch, &settings, meters);

                to_source.push_slice(scratch);
                if settings.monitor_on {
                    to_monitor.push_slice(scratch);
                }
            }
        })
        .register()?;

    let format = audio_format_pod(1);
    let mut params = [Pod::from_bytes(&format).unwrap()];
    stream.connect(
        spa::utils::Direction::Input,
        None,
        pw::stream::StreamFlags::AUTOCONNECT
            | pw::stream::StreamFlags::MAP_BUFFERS
            | pw::stream::StreamFlags::RT_PROCESS,
        &mut params,
    )?;

    Ok((stream, listener))
}

fn build_source_stream(
    core: &pw::core::CoreRc,
    cons: HeapCons<f32>,
    capture_block: Arc<AtomicUsize>,
) -> Result<(pw::stream::StreamRc, pw::stream::StreamListener<()>)> {
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CLASS => "Audio/Source",
        *pw::keys::NODE_NAME => SOURCE_NODE_NAME,
        *pw::keys::NODE_DESCRIPTION => SOURCE_DESCRIPTION,
        *pw::keys::NODE_NICK => "Vocalis",
        *pw::keys::NODE_LINK_GROUP => LINK_GROUP,
        "node.autoconnect" => "false",
    };

    let stream = pw::stream::StreamRc::new(core.clone(), "vocalis-source", props)?;
    let state = Rc::new(RefCell::new((cons, Playout::default(), Vec::<f32>::with_capacity(8192))));

    let listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let mut st = state.borrow_mut();
            let (cons, playout, scratch) = &mut *st;
            drain_playback(stream, cons, playout, &capture_block, scratch, 1, 1.0);
        })
        .register()?;

    let format = audio_format_pod(1);
    let mut params = [Pod::from_bytes(&format).unwrap()];
    stream.connect(
        spa::utils::Direction::Output,
        None,
        pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
        &mut params,
    )?;

    Ok((stream, listener))
}

fn build_monitor_stream(
    core: &pw::core::CoreRc,
    cons: HeapCons<f32>,
    capture_block: Arc<AtomicUsize>,
    params: Arc<Params>,
) -> Result<(pw::stream::StreamRc, pw::stream::StreamListener<()>)> {
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::MEDIA_ROLE => "Production",
        *pw::keys::NODE_NAME => "vocalis_monitor",
        *pw::keys::NODE_DESCRIPTION => "Vocalis monitor",
    };

    let stream = pw::stream::StreamRc::new(core.clone(), "vocalis-monitor", props)?;
    let state = Rc::new(RefCell::new((cons, Playout::default(), Vec::<f32>::with_capacity(8192))));

    let listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let mut st = state.borrow_mut();
            let (cons, playout, scratch) = &mut *st;
            let gain = db_to_lin(<f32 as crate::params::Atomizable>::get(&params.monitor_gain_db));
            drain_playback(stream, cons, playout, &capture_block, scratch, 2, gain);
        })
        .register()?;

    let format = audio_format_pod(2);
    let mut params = [Pod::from_bytes(&format).unwrap()];
    stream.connect(
        spa::utils::Direction::Output,
        None,
        pw::stream::StreamFlags::AUTOCONNECT
            | pw::stream::StreamFlags::MAP_BUFFERS
            | pw::stream::StreamFlags::RT_PROCESS,
        &mut params,
    )?;

    Ok((stream, listener))
}

/// Fills one output buffer from `cons`, duplicating mono to `channels`.
fn drain_playback(
    stream: &pw::stream::Stream,
    cons: &mut HeapCons<f32>,
    playout: &mut Playout,
    capture_block: &AtomicUsize,
    scratch: &mut Vec<f32>,
    channels: usize,
    gain: f32,
) {
    let Some(mut buffer) = stream.dequeue_buffer() else { return };
    let requested = buffer.requested() as usize;
    let datas = buffer.datas_mut();
    let Some(data) = datas.first_mut() else { return };
    let stride = 4 * channels;

    let capacity = data.data().map(|b| b.len()).unwrap_or(0) / stride;
    if capacity == 0 {
        return;
    }
    let frames = if requested > 0 { requested.min(capacity) } else { capacity };

    scratch.clear();
    scratch.resize(frames, 0.0);
    playout.read(cons, capture_block.load(Ordering::Relaxed), scratch);

    if let Some(bytes) = data.data() {
        for (frame, sample) in scratch.iter().enumerate() {
            let le = (sample * gain).to_le_bytes();
            for ch in 0..channels {
                let at = frame * stride + ch * 4;
                bytes[at..at + 4].copy_from_slice(&le);
            }
        }
    }

    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = stride as i32;
    *chunk.size_mut() = (frames * stride) as u32;
}
