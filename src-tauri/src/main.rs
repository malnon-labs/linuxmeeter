#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use lm_protocol::{
    AppState, BusId, CompParams, EngineCommand, EngineEvent, EqParams, GateParams, LimiterParams,
    StripId, Target,
};
use tauri::{Emitter, Manager};

struct AppData {
    cmd_tx: pipewire::channel::Sender<EngineCommand>,
    state: Arc<RwLock<Option<AppState>>>,
    /// Size of the last window, so the next one opens the same way.
    window_size: Mutex<Option<tauri::LogicalSize<f64>>>,
}

fn send(data: &tauri::State<AppData>, cmd: EngineCommand) -> Result<(), String> {
    data.cmd_tx.send(cmd).map_err(|_| "engine unavailable".to_string())
}

#[tauri::command]
fn get_state(data: tauri::State<AppData>) -> Result<AppState, String> {
    // The engine builds its graph asynchronously at startup; wait briefly.
    for _ in 0..50 {
        if let Some(s) = data.state.read().expect("state lock").clone() {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("engine not ready".into())
}

#[tauri::command]
fn set_gain(data: tauri::State<AppData>, target: Target, db: f64) -> Result<(), String> {
    send(&data, EngineCommand::SetGain { target, db: db as f32 })
}

#[tauri::command]
fn set_mute(data: tauri::State<AppData>, target: Target, mute: bool) -> Result<(), String> {
    send(&data, EngineCommand::SetMute { target, mute })
}

#[tauri::command]
fn set_solo(data: tauri::State<AppData>, strip_id: StripId, solo: bool) -> Result<(), String> {
    send(&data, EngineCommand::SetSolo { strip: strip_id, solo })
}

#[tauri::command]
fn set_route(data: tauri::State<AppData>, strip_id: StripId, bus: BusId, on: bool) -> Result<(), String> {
    send(&data, EngineCommand::SetRoute { strip: strip_id, bus, on })
}

#[tauri::command]
fn set_gate_params(data: tauri::State<AppData>, strip_id: StripId, params: GateParams) -> Result<(), String> {
    send(&data, EngineCommand::SetGateParams { strip: strip_id, params })
}

#[tauri::command]
fn set_comp_params(data: tauri::State<AppData>, strip_id: StripId, params: CompParams) -> Result<(), String> {
    send(&data, EngineCommand::SetCompParams { strip: strip_id, params })
}

#[tauri::command]
fn set_eq_params(data: tauri::State<AppData>, strip_id: StripId, params: EqParams) -> Result<(), String> {
    send(&data, EngineCommand::SetEqParams { strip: strip_id, params })
}

#[tauri::command]
fn set_limiter_params(data: tauri::State<AppData>, bus: BusId, params: LimiterParams) -> Result<(), String> {
    send(&data, EngineCommand::SetLimiterParams { bus, params })
}

#[tauri::command]
fn set_strip_device(data: tauri::State<AppData>, strip_id: StripId, hw_key: String) -> Result<(), String> {
    send(&data, EngineCommand::SetStripDevice { strip: strip_id, hw_key })
}

#[tauri::command]
fn set_bus_target(data: tauri::State<AppData>, bus: BusId, hw_key: String) -> Result<(), String> {
    send(&data, EngineCommand::SetBusTarget { bus, hw_key })
}

#[tauri::command]
fn set_default_output(data: tauri::State<AppData>, on: bool) -> Result<(), String> {
    send(&data, EngineCommand::SetDefaultOutput { on })
}

#[tauri::command]
fn set_app_strip(data: tauri::State<AppData>, app: String, strip: Option<u32>) -> Result<(), String> {
    send(&data, EngineCommand::SetAppStrip { app, strip })
}

#[tauri::command]
fn restart_audio(data: tauri::State<AppData>) -> Result<(), String> {
    send(&data, EngineCommand::RestartAudio)
}

/// Start/stop metering to follow the window: nothing needs meters while there
/// is none.
fn set_meters<R: tauri::Runtime, M: Manager<R>>(manager: &M, on: bool) {
    if let Some(data) = manager.try_state::<AppData>() {
        let _ = data.cmd_tx.send(EngineCommand::SetMetersEnabled { on });
    }
}

/// Focus the mixer window, building it (and its webview) if there is none.
/// It is destroyed on close so a mixer in the tray carries no web engine.
fn show_mixer(app: &tauri::AppHandle) -> tauri::Result<()> {
    let window = match app.get_webview_window("main") {
        Some(w) => w,
        None => {
            let mut config = app.config().app.windows.first().expect("window config").clone();
            if let Some(size) = *app.state::<AppData>().window_size.lock().expect("size lock") {
                config.width = size.width;
                config.height = size.height;
            }
            tauri::WebviewWindowBuilder::from_config(app, &config)?.build()?
        }
    };
    window.show()?;
    window.unminimize()?;
    window.set_focus()?;
    set_meters(app, true);
    Ok(())
}

fn remember_size(window: &tauri::Window) {
    // A maximized size would reopen as a huge floating window.
    if window.is_maximized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return;
    }
    if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
        let data = window.state::<AppData>();
        *data.window_size.lock().expect("size lock") = Some(size.to_logical(scale));
    }
}

/// WebKit keeps a closed window's web process alive, and starts another one
/// for the next window. End it with the window to get its memory back.
fn end_web_process(window: &tauri::Window) {
    if let Some(w) = window.app_handle().get_webview_window(window.label()) {
        let result = w.with_webview(|webview| {
            use webkit2gtk::WebViewExt;
            webview.inner().terminate_web_process();
        });
        if let Err(e) = result {
            tracing::warn!("could not end the web process: {e}");
        }
    }
}

/// Tray icon: a left click opens or closes the mixer, a right click shows the
/// menu. Closing
/// the window destroys it; the engine (and all virtual devices) keeps running
/// until Quit.
fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let show = tauri::menu::MenuItem::with_id(app, "show", "Show mixer", true, None::<&str>)?;
    let quit = tauri::menu::MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = tauri::menu::Menu::with_items(app, &[&show, &quit])?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().expect("window icon").clone())
        .tooltip("linuxmeeter")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                toggle_mixer(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => open_mixer(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// At login the desktop's tray may not be up yet, so keep trying without
/// blocking the UI. A mixer started minimized opens its window if there is
/// still no tray after ten seconds, and gets the icon whenever one appears.
fn wait_for_tray(app: tauri::AppHandle, minimized: bool) {
    std::thread::spawn(move || {
        for attempt in 1.. {
            std::thread::sleep(Duration::from_millis(if attempt <= 20 { 500 } else { 5000 }));
            let (tx, rx) = std::sync::mpsc::channel();
            let handle = app.clone();
            let queued = app.run_on_main_thread(move || {
                let _ = tx.send(build_tray(&handle).map_err(|e| e.to_string()));
            });
            match (queued, rx.recv()) {
                (Ok(()), Ok(Ok(()))) => return,
                (Ok(()), Ok(Err(e))) => {
                    if attempt == 20 {
                        tracing::warn!("no tray icon yet: {e}");
                        if minimized {
                            let handle = app.clone();
                            let _ = app.run_on_main_thread(move || open_mixer(&handle));
                        }
                    }
                }
                _ => return, // the app is shutting down
            }
        }
    });
}

/// Close an open window back to the tray; otherwise bring the mixer up.
fn toggle_mixer(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // Wayland does not tell a window it was minimized, so there a click on
        // a minimized mixer closes it and the next one brings it back.
        if !window.is_minimized().unwrap_or(false) {
            if let Err(e) = window.close() {
                tracing::error!("could not close the mixer window: {e}");
            }
            return;
        }
    }
    open_mixer(app);
}

fn open_mixer(app: &tauri::AppHandle) {
    if let Err(e) = show_mixer(app) {
        tracing::error!("could not open the mixer window: {e}");
    }
}

fn autostart_path() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").expect("HOME not set")).join(".config")
        })
        .join("autostart/linuxmeeter.desktop")
}

#[tauri::command]
fn get_autostart() -> bool {
    autostart_path().exists()
}

#[tauri::command]
fn set_autostart(on: bool) -> Result<(), String> {
    let path = autostart_path();
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=linuxmeeter\nComment=Virtual audio mixer\nExec={} --minimized\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, entry).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let engine = lm_engine::engine::spawn();
    let cmd_tx = engine.cmd_tx.clone();
    let state: Arc<RwLock<Option<AppState>>> = Arc::new(RwLock::new(None));

    tauri::Builder::default()
        .manage(AppData {
            cmd_tx: engine.cmd_tx.clone(),
            state: state.clone(),
            window_size: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_gain,
            set_mute,
            set_solo,
            set_route,
            set_gate_params,
            set_comp_params,
            set_eq_params,
            set_limiter_params,
            set_strip_device,
            set_bus_target,
            set_default_output,
            restart_audio,
            set_app_strip,
            get_autostart,
            set_autostart,
        ])
        .setup(move |app| {
            // Pump engine events into the webview.
            let handle = app.handle().clone();
            let evt_rx = engine.evt_rx;
            std::thread::Builder::new()
                .name("lm-event-pump".into())
                .spawn(move || {
                    while let Ok(evt) = evt_rx.recv() {
                        match evt {
                            EngineEvent::State(s) => {
                                *state.write().expect("state lock") = Some(s.clone());
                                let _ = handle.emit("state_changed", &s);
                            }
                            EngineEvent::Meters(f) => {
                                let _ = handle.emit("meters", &f);
                            }
                        }
                    }
                })
                .expect("spawn event pump");

            let minimized = std::env::args().any(|a| a == "--minimized");
            if build_tray(app.handle()).is_err() {
                wait_for_tray(app.handle().clone(), minimized);
            }
            if minimized {
                set_meters(app, false);
            } else {
                show_mixer(app.handle())?;
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { .. } => {
                remember_size(window);
                end_web_process(window);
            }
            tauri::WindowEvent::Destroyed => set_meters(window, false),
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error building linuxmeeter")
        .run(move |app, event| match event {
            // Closing the last window is not quitting; only the tray's Quit
            // (which carries an exit code) ends the process. With no tray,
            // closing the window has to quit.
            tauri::RunEvent::ExitRequested { code: None, api, .. } if app.tray_by_id("main").is_some() => {
                api.prevent_exit()
            }
            tauri::RunEvent::Exit => {
                // Graceful engine shutdown -> modules unload -> zero lm.* nodes left.
                let _ = cmd_tx.send(EngineCommand::Shutdown);
                std::thread::sleep(Duration::from_millis(200));
            }
            _ => {}
        });
}
