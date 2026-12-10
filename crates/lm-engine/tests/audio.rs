//! Integration tests against a real PipeWire daemon — real filter-chain
//! modules, real LSP plugins, real audio samples — with no hardware and no
//! human listening.
//!
//! These are `#[ignore]`d so a bare `cargo test` never touches an audio graph.
//! Run them with `make test-audio`, which starts a private daemon (a null sink,
//! no session manager, its own socket) and points this process at it.
//!
//! The rig deliberately uses the engine's own building blocks — `LoadedModule`,
//! `LinkManager`, `MeterTap`, `params` — so a regression in any of them shows
//! up here as silence or a wrong level, exactly as a user would hear it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use lm_engine::filterchain::{bus_args, virtual_strip_args, LoadedModule};
use lm_engine::links::LinkManager;
use lm_engine::meter::{MeterAccum, MeterTap};
use lm_engine::params;
use lm_engine::registry::{parse, GraphModel, PortDirection};
use lm_protocol::{BusState, LimiterParams, StripKind, StripState};

use pipewire::context::ContextRc;
use pipewire::core::CoreRc;
use pipewire::main_loop::MainLoopRc;
use pipewire::node::Node;
use pipewire::properties::properties;
use pipewire::stream::{StreamFlags, StreamListener, StreamRc};
use pipewire::types::ObjectType;

const RATE: u32 = 48000;
const SINK: &str = "alsa_output.lm-test-sink";

/// Guard against ever running these against the user's live audio session,
/// where they would create real devices and rewire real links.
fn require_private_daemon() {
    assert_eq!(
        std::env::var("LM_TEST_DAEMON").ok().as_deref(),
        Some("1"),
        "audio tests must run against the private daemon — use `make test-audio`, \
         not a bare `cargo test -- --ignored`"
    );
}

struct State {
    model: GraphModel,
    links: LinkManager,
    /// Node names we want proxies for, so params can be written to them.
    wanted: HashSet<String>,
    nodes: HashMap<String, Node>,
}

/// A PipeWire client with a graph model, a link reconciler, and whatever
/// modules/taps/streams a test has created. Everything lives on one main loop.
struct Rig {
    mainloop: MainLoopRc,
    context: ContextRc,
    core: CoreRc,
    state: Rc<RefCell<State>>,
    modules: Vec<LoadedModule>,
    taps: Vec<MeterTap>,
    tones: Vec<Tone>,
    /// The registry proxy must outlive its listener — dropping it silently
    /// unsubscribes and the graph model stays empty forever.
    _registry: pipewire::registry::RegistryRc,
    _reg_listener: pipewire::registry::Listener,
}

impl Rig {
    fn new() -> Self {
        require_private_daemon();
        pipewire::init();

        let mainloop = MainLoopRc::new(None).expect("main loop");
        let context = ContextRc::new(&mainloop, None).expect("context");
        let core = context.connect_rc(None).expect("connect to the test daemon");
        let registry = core.get_registry_rc().expect("registry");

        let state = Rc::new(RefCell::new(State {
            model: GraphModel::default(),
            links: LinkManager::default(),
            wanted: HashSet::new(),
            nodes: HashMap::new(),
        }));

        // Mirror the engine: track globals, bind wanted control nodes, and
        // reconcile links whenever ports appear.
        let reg_listener = {
            let state = state.clone();
            let state_rm = state.clone();
            let core_cb = core.clone();
            let registry_weak = registry.downgrade();
            registry
                .add_listener_local()
                .global(move |global| {
                    let mut s = state.borrow_mut();
                    match global.type_ {
                        ObjectType::Node => {
                            let Some(props) = global.props else { return };
                            let Some(n) = parse::node(global.id, props) else { return };
                            let name = n.name.clone();
                            s.model.nodes.insert(global.id, n);
                            if s.wanted.contains(&name) && !s.nodes.contains_key(&name) {
                                if let Some(registry) = registry_weak.upgrade() {
                                    if let Ok(node) = registry.bind::<Node, _>(global) {
                                        s.nodes.insert(name, node);
                                    }
                                }
                            }
                        }
                        ObjectType::Port => {
                            let Some(props) = global.props else { return };
                            if let Some(p) = parse::port(global.id, props) {
                                s.model.ports.insert(global.id, p);
                                let State { links, model, .. } = &mut *s;
                                links.reconcile(&core_cb, model);
                            }
                        }
                        ObjectType::Link => {
                            let Some(props) = global.props else { return };
                            if let Some(l) = parse::link(global.id, props) {
                                s.model.links.insert(global.id, l);
                            }
                        }
                        _ => {}
                    }
                })
                .global_remove(move |id| {
                    let mut s = state_rm.borrow_mut();
                    if let Some(n) = s.model.nodes.get(&id) {
                        let name = n.name.clone();
                        s.nodes.remove(&name);
                    }
                    s.model.remove_global(id);
                    let State { links, model, .. } = &mut *s;
                    links.prune_dead(model);
                })
                .register()
        };

        let rig = Self {
            mainloop,
            context,
            core,
            state,
            modules: Vec::new(),
            taps: Vec::new(),
            tones: Vec::new(),
            _registry: registry,
            _reg_listener: reg_listener,
        };
        rig.settle(300); // initial enumeration
        rig
    }

    /// Run the loop for `ms`, letting globals arrive, links reconcile, and
    /// audio flow.
    fn settle(&self, ms: u64) {
        let ml = self.mainloop.clone();
        let timer = self.mainloop.loop_().add_timer(move |_| ml.quit());
        timer
            .update_timer(Some(Duration::from_millis(ms)), None)
            .into_result()
            .expect("arm timer");
        self.mainloop.run();
    }

    fn want_control(&mut self, node_name: &str) {
        self.state.borrow_mut().wanted.insert(node_name.to_string());
    }

    fn load(&mut self, args: &str) {
        let module = LoadedModule::load(&self.context, "libpipewire-module-filter-chain", args)
            .expect("filter-chain module must load (is lsp-plugins-lv2 installed?)");
        self.modules.push(module);
    }

    fn route(&mut self, from: &str, to: &str, on: bool) {
        let mut s = self.state.borrow_mut();
        s.links.set_route(from, to, on);
        let State { links, model, .. } = &mut *s;
        links.reconcile(&self.core, model);
    }

    /// Tap `target`'s output. Returns the accumulator the meter drains.
    fn tap(&mut self, key: &str, target: &str) -> Arc<MeterAccum> {
        let tap = MeterTap::new(self.core.clone(), key).expect("meter tap");
        let accum = tap.accum.clone();
        let node_name = tap.node_name.clone();
        self.taps.push(tap);
        self.route(target, &node_name, true);
        accum
    }

    fn tone(&mut self, name: &str, freq: f32, amplitude: f32) {
        self.tones.push(Tone::new(self.core.clone(), name, freq, amplitude));
    }

    fn set_props(&self, node_name: &str, bytes: &[u8]) {
        let s = self.state.borrow();
        let node = s
            .nodes
            .get(node_name)
            .unwrap_or_else(|| panic!("no proxy bound for {node_name}; call want_control first"));
        let pod = libspa::pod::Pod::from_bytes(bytes).expect("valid pod");
        node.set_param(libspa::param::ParamType::Props, 0, pod);
    }

    fn node_exists(&self, name: &str) -> bool {
        self.state.borrow().model.node_by_name(name).is_some()
    }

    fn node_media_class(&self, name: &str) -> Option<String> {
        self.state.borrow().model.node_by_name(name).map(|n| n.media_class.clone())
    }

    fn node_names_starting_with(&self, prefix: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .state
            .borrow()
            .model
            .nodes
            .values()
            .filter(|n| n.name.starts_with(prefix))
            .map(|n| n.name.clone())
            .collect();
        v.sort();
        v
    }

    /// How many links currently join these two nodes.
    fn link_count(&self, out_node: &str, in_node: &str) -> usize {
        let s = self.state.borrow();
        let (Some(o), Some(i)) =
            (s.model.node_by_name(out_node), s.model.node_by_name(in_node))
        else {
            return 0;
        };
        let outs: Vec<u32> = s.model.node_ports(o.id, PortDirection::Out).iter().map(|p| p.id).collect();
        let ins: Vec<u32> = s.model.node_ports(i.id, PortDirection::In).iter().map(|p| p.id).collect();
        s.model
            .links
            .values()
            .filter(|l| outs.contains(&l.output_port) && ins.contains(&l.input_port))
            .count()
    }

    /// Let audio flow, then read the meter. Drains once first so the reading
    /// covers only the measured window.
    fn measure(&self, accum: &MeterAccum, ms: u64) -> [f32; 4] {
        accum.drain();
        self.settle(ms);
        accum.drain()
    }
}

/// A sine generator: the signal under test.
struct Tone {
    _stream: StreamRc,
    _listener: StreamListener<f32>,
}

impl Tone {
    fn new(core: CoreRc, name: &str, freq: f32, amplitude: f32) -> Self {
        let props = properties! {
            *pipewire::keys::MEDIA_TYPE => "Audio",
            *pipewire::keys::MEDIA_CATEGORY => "Playback",
            *pipewire::keys::NODE_NAME => name,
            *pipewire::keys::NODE_AUTOCONNECT => "false",
            "node.virtual" => "true",
        };
        let stream = StreamRc::new(core, name, props).expect("tone stream");

        let step = 2.0 * std::f32::consts::PI * freq / RATE as f32;
        // user data = running phase, so the waveform is continuous across buffers
        let listener = stream
            .add_local_listener_with_user_data::<f32>(0.0)
            .process(move |stream, phase| {
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                let datas = buffer.datas_mut();
                let Some(data) = datas.first_mut() else { return };
                const STRIDE: usize = 8; // 2 channels * f32
                let Some(slice) = data.data() else { return };
                let frames = slice.len() / STRIDE;
                for f in 0..frames {
                    let v = amplitude * phase.sin();
                    *phase += step;
                    if *phase > std::f32::consts::TAU {
                        *phase -= std::f32::consts::TAU;
                    }
                    let bytes = v.to_ne_bytes();
                    slice[f * STRIDE..f * STRIDE + 4].copy_from_slice(&bytes);
                    slice[f * STRIDE + 4..f * STRIDE + 8].copy_from_slice(&bytes);
                }
                let chunk = data.chunk_mut();
                *chunk.offset_mut() = 0;
                *chunk.stride_mut() = STRIDE as i32;
                *chunk.size_mut() = (frames * STRIDE) as u32;
            })
            .register()
            .expect("tone listener");

        let mut info = libspa::param::audio::AudioInfoRaw::new();
        info.set_format(libspa::param::audio::AudioFormat::F32LE);
        info.set_rate(RATE);
        info.set_channels(2);
        let mut position = [0u32; libspa::sys::SPA_AUDIO_MAX_CHANNELS as usize];
        position[0] = libspa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = libspa::sys::SPA_AUDIO_CHANNEL_FR;
        info.set_position(position);

        let obj = libspa::pod::Object {
            type_: libspa::utils::SpaTypes::ObjectParamFormat.as_raw(),
            id: libspa::param::ParamType::EnumFormat.as_raw(),
            properties: info.into(),
        };
        let bytes = libspa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &libspa::pod::Value::Object(obj),
        )
        .expect("serialize format")
        .0
        .into_inner();
        let mut params = [libspa::pod::Pod::from_bytes(&bytes).expect("format pod")];

        stream
            .connect(libspa::utils::Direction::Output, None, StreamFlags::MAP_BUFFERS, &mut params)
            .expect("connect tone");

        Self { _stream: stream, _listener: listener }
    }
}

// ---- helpers ---------------------------------------------------------------

fn strip(id: u32) -> StripState {
    let mut s = StripState {
        denoise: None,
        id,
        kind: StripKind::Virtual,
        label: format!("Test Strip {id}"),
        hw_key: None,
        online: true,
        gain_db: 0.0,
        mute: false,
        solo: false,
        routes: Default::default(),
        gate: Default::default(),
        comp: Default::default(),
        eq: Default::default(),
    };
    s.gain_db = 0.0;
    s
}

fn bus_a1() -> BusState {
    BusState {
        id: lm_protocol::BusId::A1,
        label: "Test A1".into(),
        target_hw_key: Some(SINK.into()),
        online: true,
        gain_db: 0.0,
        mute: false,
        limiter: LimiterParams::default(),
    }
}

/// Put the DSP into a known, transparent state — the plugins' own defaults are
/// not necessarily unity gain.
fn make_transparent(rig: &Rig, control_node: &str) {
    rig.set_props(control_node, &params::filter_params(&[("gate:enabled", 0.0), ("comp:enabled", 0.0), ("eq:enabled", 0.0)]));
    rig.set_props(control_node, &params::channel_volumes(1.0));
    rig.set_props(control_node, &params::mute(false));
}

/// Build the production signal path: tone -> strip (gate/comp/eq) -> A1
/// (limiter) -> null sink, with meter taps on the strip and bus outputs.
fn full_chain(amplitude: f32) -> (Rig, Arc<MeterAccum>, Arc<MeterAccum>, StripState, BusState) {
    let mut rig = Rig::new();
    let s = strip(1);
    let b = bus_a1();

    rig.want_control(&s.control_node());
    rig.want_control(&b.in_node());
    rig.load(&virtual_strip_args(&s.node_base(), &s.label, false));
    rig.load(&bus_args(&b.node_base(), &b.label, b.target_hw_key.as_deref()));
    rig.settle(400);

    rig.tone("lm.test.tone", 1000.0, amplitude);
    rig.settle(200);

    rig.route("lm.test.tone", &s.node_base(), true);
    rig.route(&s.out_node(), &b.in_node(), true);
    rig.route(&b.tap_node(), SINK, true);

    let strip_meter = rig.tap("test-strip", &s.out_node());
    let bus_meter = rig.tap("test-bus", &b.tap_node());
    rig.settle(500);

    make_transparent(&rig, &s.control_node());
    rig.set_props(&b.in_node(), &params::filter_params(&[("lim:enabled", 0.0)]));
    rig.set_props(&b.in_node(), &params::channel_volumes(1.0));
    rig.settle(300);

    (rig, strip_meter, bus_meter, s, b)
}

// ---- tests -----------------------------------------------------------------

/// The cleanliness invariant: every node we create must vanish with the module
/// that made it. A leak here means stale devices in the user's session.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn strip_module_appears_and_vanishes() {
    let mut rig = Rig::new();
    let s = strip(1);

    assert!(!rig.node_exists(&s.node_base()), "graph must start clean");

    rig.load(&virtual_strip_args(&s.node_base(), &s.label, false));
    rig.settle(400);

    assert!(rig.node_exists(&s.node_base()), "strip sink did not appear");
    assert!(rig.node_exists(&s.out_node()), "strip output did not appear");
    assert_eq!(
        rig.node_media_class(&s.node_base()).as_deref(),
        Some("Audio/Sink"),
        "apps must see the strip as a playback device"
    );

    rig.modules.clear(); // drop unloads the module
    rig.settle(400);

    assert_eq!(
        rig.node_names_starting_with("lm."),
        Vec::<String>::new(),
        "unloading must leave zero lm.* nodes behind"
    );
}

/// B buses are the virtual microphones other apps select.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn b_bus_appears_as_a_microphone() {
    let mut rig = Rig::new();
    let b = BusState {
        id: lm_protocol::BusId::B1,
        label: "Test B1".into(),
        target_hw_key: None,
        online: true,
        gain_db: 0.0,
        mute: false,
        limiter: LimiterParams::default(),
    };

    rig.load(&bus_args(&b.node_base(), &b.label, None));
    rig.settle(400);

    assert_eq!(
        rig.node_media_class(&b.node_base()).as_deref(),
        Some("Audio/Source"),
        "a B bus must be selectable as a microphone"
    );
    assert!(rig.node_exists(&b.in_node()), "bus mix input did not appear");
}

/// Toggling a route must create and destroy real links, not just bookkeeping.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn routing_matrix_creates_and_destroys_links() {
    let mut rig = Rig::new();
    let s = strip(1);
    let b = bus_a1();

    rig.load(&virtual_strip_args(&s.node_base(), &s.label, false));
    rig.load(&bus_args(&b.node_base(), &b.label, b.target_hw_key.as_deref()));
    rig.settle(500);

    assert_eq!(rig.link_count(&s.out_node(), &b.in_node()), 0, "no links before routing");

    rig.route(&s.out_node(), &b.in_node(), true);
    rig.settle(400);
    assert_eq!(
        rig.link_count(&s.out_node(), &b.in_node()),
        2,
        "a stereo route is exactly two links: FL->FL and FR->FR"
    );

    rig.route(&s.out_node(), &b.in_node(), false);
    rig.settle(400);
    assert_eq!(rig.link_count(&s.out_node(), &b.in_node()), 0, "route off must tear the links down");
}

/// The end-to-end proof: a known sine played into a strip comes out of the bus
/// at the level it went in, having passed through both LSP filter chains.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn tone_travels_the_full_chain_at_the_expected_level() {
    // -6 dBFS peak, -9 dBFS RMS for a sine.
    let (rig, strip_meter, bus_meter, _s, _b) = full_chain(0.5);

    let [strip_peak, _, strip_rms, _] = rig.measure(&strip_meter, 500);
    assert!(
        (strip_peak - -6.02).abs() < 1.5,
        "strip peak {strip_peak} dBFS, expected about -6; is audio reaching the strip at all?"
    );
    assert!((strip_rms - -9.03).abs() < 1.5, "strip rms {strip_rms} dBFS, expected about -9");

    let [bus_peak, _, bus_rms, _] = rig.measure(&bus_meter, 500);
    assert!(
        (bus_peak - -6.02).abs() < 1.5,
        "bus peak {bus_peak} dBFS, expected about -6; the routing matrix or limiter changed the level"
    );
    assert!((bus_rms - -9.03).abs() < 1.5, "bus rms {bus_rms} dBFS, expected about -9");
}

/// Volume is applied as a Props pod carrying *linear* gain. If `db_to_linear`
/// were wrong — or the pod went to the wrong node — the level would not move
/// by the amount asked for.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn strip_gain_moves_the_metered_level_by_the_requested_db() {
    let (rig, _strip_meter, bus_meter, s, _b) = full_chain(0.5);

    let before = rig.measure(&bus_meter, 500)[0];
    assert!(before > -20.0, "no signal to attenuate (peak {before} dBFS)");

    rig.set_props(&s.control_node(), &params::channel_volumes(params::db_to_linear(-12.0)));
    rig.settle(300);

    let after = rig.measure(&bus_meter, 500)[0];
    let delta = before - after;
    assert!(
        (delta - 12.0).abs() < 1.5,
        "asked for -12 dB, meter moved {delta:.2} dB ({before:.2} -> {after:.2})"
    );
}

/// Mute must actually silence the audio, not just grey out a button.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn mute_silences_the_strip() {
    let (rig, _strip_meter, bus_meter, s, _b) = full_chain(0.5);

    let before = rig.measure(&bus_meter, 400)[0];
    assert!(before > -20.0, "no signal to mute (peak {before} dBFS)");

    rig.set_props(&s.control_node(), &params::mute(true));
    rig.settle(300);
    let muted = rig.measure(&bus_meter, 400)[0];
    assert!(muted < -60.0, "muted strip still metering {muted} dBFS");

    rig.set_props(&s.control_node(), &params::mute(false));
    rig.settle(300);
    let unmuted = rig.measure(&bus_meter, 400)[0];
    assert!(unmuted > -20.0, "unmute did not restore audio (peak {unmuted} dBFS)");
}

/// The gate threshold is written as linear gain. A gate set well above the
/// signal must close; set well below, it must pass. This is the DSP-control
/// path end to end: dB -> linear -> Props -> LSP control port -> audible.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn gate_threshold_opens_and_closes_the_signal() {
    let (rig, _strip_meter, bus_meter, s, _b) = full_chain(0.5); // -6 dBFS

    // Threshold far above the signal: the gate should shut it out.
    rig.set_props(
        &s.control_node(),
        &params::filter_params(&[
            ("gate:enabled", 1.0),
            ("gate:gt", params::db_to_linear(-1.0)),
            ("gate:at", 1.0),
            ("gate:rt", 10.0),
            ("gate:hold", 0.0),
        ]),
    );
    rig.settle(400);
    let closed = rig.measure(&bus_meter, 500)[0];

    // Threshold far below the signal: it should pass again.
    rig.set_props(
        &s.control_node(),
        &params::filter_params(&[("gate:gt", params::db_to_linear(-60.0))]),
    );
    rig.settle(400);
    let open = rig.measure(&bus_meter, 500)[0];

    assert!(
        open - closed > 12.0,
        "gate made little difference: closed {closed:.1} dBFS vs open {open:.1} dBFS"
    );
    assert!(open > -20.0, "gate never reopened (peak {open} dBFS)");
}

/// Next engine event matching `want`, or panic after five seconds.
fn wait_for(
    rx: &std::sync::mpsc::Receiver<lm_protocol::EngineEvent>,
    what: &str,
    want: impl Fn(&lm_protocol::EngineEvent) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(e) if want(&e) => return,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    panic!("timed out waiting for {what}");
}

/// The window is destroyed when hidden and rebuilt from the last snapshot, so
/// hiding must publish one that includes changes which emit no event (gains).
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn hiding_the_mixer_publishes_the_latest_gains_and_showing_resumes_meters() {
    use lm_protocol::{BusId, EngineCommand, EngineEvent, Target};
    require_private_daemon();
    let engine = lm_engine::engine::spawn();
    wait_for(&engine.evt_rx, "the first snapshot", |e| matches!(e, EngineEvent::State(_)));
    let send = |c| assert!(engine.cmd_tx.send(c).is_ok(), "engine gone");

    // Startup emits snapshots while our own nodes appear; let those finish, or
    // one of them would carry the new gain and hide a missing publish.
    let settled = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < settled {
        let _ = engine.evt_rx.recv_timeout(Duration::from_millis(100));
    }
    while engine.evt_rx.try_recv().is_ok() {}

    send(EngineCommand::SetGain { target: Target::Bus { bus: BusId::A1 }, db: -7.0 });
    send(EngineCommand::SetMetersEnabled { on: false });
    wait_for(&engine.evt_rx, "a snapshot with the new gain", |e| {
        matches!(e, EngineEvent::State(s) if s.buses.iter().any(|b| b.id == BusId::A1 && b.gain_db == -7.0))
    });

    send(EngineCommand::SetMetersEnabled { on: true });
    wait_for(&engine.evt_rx, "meter frames", |e| matches!(e, EngineEvent::Meters(_)));

    send(EngineCommand::Shutdown);
    std::thread::sleep(Duration::from_millis(300));
}

/// The denoiser graph mixes a builtin node with a LADSPA plugin; a bad port
/// name only shows up when PipeWire actually loads it.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn denoised_hardware_strip_loads() {
    require_private_daemon();
    let Some(plugin) = lm_engine::filterchain::rnnoise_plugin() else {
        eprintln!("RNNoise plugin not installed; nothing to check");
        return;
    };
    let mut rig = Rig::new();
    rig.load(&lm_engine::filterchain::hardware_strip_args("lm.strip.9", "Mic", SINK, Some(&plugin)));
    rig.settle(600);
    assert!(rig.node_exists("lm.strip.9.out"), "denoised strip did not appear");
}

/// The restart button: whatever touches a real device is recreated, the virtual
/// devices apps are connected to are left alone, and routing comes back.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn restart_audio_reloads_hardware_paths_and_leaves_virtual_devices_up() {
    use lm_engine::persist::{save_profile, Profile};
    use lm_protocol::{BusId, EngineCommand};
    require_private_daemon();

    // The daemon has no microphone, so describe a mixer that has one.
    let mut mic = strip(1);
    mic.kind = StripKind::Hardware;
    mic.hw_key = Some(SINK.into());
    mic.routes.insert(BusId::A1, true);
    let mut system = strip(2);
    system.routes.insert(BusId::A1, true);
    let a1 = bus_a1();
    let mut b1 = bus_a1();
    b1.id = BusId::B1;
    b1.target_hw_key = None;
    let profile = Profile {
        apps: Default::default(),
        released_apps: Default::default(),
        take_default_output: false,
        strips: vec![mic.clone(), system.clone()],
        buses: vec![a1.clone(), b1.clone()],
    };
    save_profile("Default", &profile).expect("write test profile");

    let rig = Rig::new();
    let engine = lm_engine::engine::spawn();
    rig.settle(1500);
    let serial = |node: String| {
        let found = rig.state.borrow().model.node_by_name(&node).map(|n| n.serial);
        found.unwrap_or_else(|| panic!("{node} is missing"))
    };
    let reloaded = [mic.out_node(), a1.in_node()];
    let kept = [system.control_node(), system.out_node(), b1.in_node(), b1.tap_node()];
    let reloaded_before: Vec<u64> = reloaded.iter().cloned().map(serial).collect();
    let kept_before: Vec<u64> = kept.iter().cloned().map(serial).collect();

    assert!(engine.cmd_tx.send(EngineCommand::RestartAudio).is_ok(), "engine gone");
    rig.settle(1500);

    for (node, before) in reloaded.iter().zip(reloaded_before) {
        assert_ne!(serial(node.clone()), before, "{node} was not reloaded");
    }
    for (node, before) in kept.iter().zip(kept_before) {
        assert_eq!(serial(node.clone()), before, "{node} should have been left alone");
    }
    assert_eq!(rig.link_count(&mic.out_node(), &a1.in_node()), 2, "mic route lost");
    assert_eq!(rig.link_count(&system.out_node(), &a1.in_node()), 2, "system route lost");

    assert!(engine.cmd_tx.send(EngineCommand::Shutdown).is_ok());
    std::thread::sleep(Duration::from_millis(300));
    let _ = std::fs::remove_file(
        std::path::Path::new(&std::env::var("XDG_CONFIG_HOME").expect("test config dir"))
            .join("linuxmeeter/profiles/Default.toml"),
    );
}

/// A remembered app is told where to play through the session manager's
/// metadata: when the rule is set, and again after the mixer comes back with
/// new sinks underneath it. The test daemon has no session manager to act on
/// it, so this watches what the engine writes.
#[test]
#[ignore = "requires a PipeWire daemon; run with `make test-audio`"]
fn remembered_apps_are_pointed_at_their_strip_even_after_a_restart() {
    use lm_engine::persist::{load_profile, save_profile, Profile};
    use lm_protocol::{EngineCommand, EngineEvent};
    use pipewire::metadata::Metadata;
    require_private_daemon();

    let system = strip(2);
    save_profile(
        "Default",
        &Profile { take_default_output: false, strips: vec![system.clone()], buses: vec![bus_a1()], apps: Default::default(), released_apps: Default::default() },
    )
    .expect("write test profile");

    let mut rig = Rig::new();
    rig.tone("some-player", 440.0, 0.1);
    rig.settle(500);
    // Watch it the way the engine does, by binding it from the registry.
    // (subject, value) of every target.object write.
    let writes = Rc::new(RefCell::new(Vec::<(u32, String)>::new()));
    let watched = Rc::new(RefCell::new(Vec::new()));
    let registry = rig.core.get_registry_rc().expect("registry");
    let _watch = {
        let writes = writes.clone();
        let watched = watched.clone();
        let registry_weak = registry.downgrade();
        registry
            .add_listener_local()
            .global(move |global| {
                if global.type_ != ObjectType::Metadata
                    || global.props.and_then(|p| p.get("metadata.name")) != Some("default")
                {
                    return;
                }
                let Some(registry) = registry_weak.upgrade() else { return };
                let metadata: Metadata = registry.bind(global).expect("bind metadata");
                let writes = writes.clone();
                let listener = metadata
                    .add_listener_local()
                    .property(move |subject, key, _type, value| {
                        if key == Some("target.object") {
                            writes.borrow_mut().push((subject, value.unwrap_or_default().to_string()));
                        }
                        0
                    })
                    .register();
                watched.borrow_mut().push((metadata, listener));
            })
            .register()
    };
    rig.settle(500);
    let app_id = rig.state.borrow().model.node_by_name("some-player").expect("app stream").id;
    let sink_serial = |rig: &Rig| rig.state.borrow().model.node_by_name(&system.node_base()).expect("strip sink").serial;
    let last_write = || writes.borrow().iter().rev().find(|w| w.0 == app_id).map(|w| w.1.clone());

    let engine = lm_engine::engine::spawn();
    rig.settle(1500);
    assert_eq!(last_write(), None, "an app with no rule must be left alone");
    let apps = std::iter::from_fn(|| engine.evt_rx.try_recv().ok())
        .filter_map(|e| match e {
            EngineEvent::State(s) => Some(s.apps),
            _ => None,
        })
        .last()
        .expect("a snapshot");
    let name = apps.iter().find(|a| a.playing).expect("the app is listed").name.clone();

    let send = |c| assert!(engine.cmd_tx.send(c).is_ok(), "engine gone");
    send(EngineCommand::SetAppStrip { app: name.clone(), strip: Some(system.id) });
    rig.settle(800);
    let first = sink_serial(&rig);
    assert_eq!(last_write(), Some(first.to_string()));

    send(EngineCommand::Shutdown);
    rig.settle(800);
    let saved = load_profile("Default").expect("saved profile");
    assert_eq!(saved.apps.get(&name), Some(&system.id), "the rule was not saved");

    let engine = lm_engine::engine::spawn();
    rig.settle(1500);
    let second = sink_serial(&rig);
    assert_ne!(first, second, "the restarted mixer has a new sink");
    assert_eq!(last_write(), Some(second.to_string()));

    let send = |c| assert!(engine.cmd_tx.send(c).is_ok(), "engine gone");
    send(EngineCommand::SetAppStrip { app: name, strip: None });
    rig.settle(500);
    assert_eq!(last_write(), Some("-1".into()), "forgetting an app releases it");

    // Forgotten while closed: the session manager still has the old target
    // saved, so the app must be released when it next opens.
    send(EngineCommand::SetAppStrip { app: "later-player".into(), strip: Some(system.id) });
    send(EngineCommand::SetAppStrip { app: "later-player".into(), strip: None });
    rig.settle(300);
    rig.tone("later-player", 330.0, 0.1);
    rig.settle(1500);
    let later = rig.state.borrow().model.node_by_name("later-player").expect("second app").id;
    let released = writes.borrow().iter().rev().find(|w| w.0 == later).map(|w| w.1.clone());
    assert_eq!(released, Some("-1".into()), "forgotten while closed, never released");

    send(EngineCommand::Shutdown);
    rig.settle(300);
    let _ = std::fs::remove_file(
        std::path::Path::new(&std::env::var("XDG_CONFIG_HOME").expect("test config dir"))
            .join("linuxmeeter/profiles/Default.toml"),
    );
}
