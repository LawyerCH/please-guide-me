//! Screenshot/scroll capture flow, overlay and completion commands.
use super::*;

// ---------------------------------------------------------------------------
// Capture flow commands (Windows startup is dispatched from a worker thread)
// ---------------------------------------------------------------------------

pub(crate) fn capture_context(session: &CaptureSession) -> CaptureContextDto {
    let display = &session.display;
    CaptureContextDto {
        capture_id: session.capture_id,
        initial_mode: session.initial_mode,
        display_width: display.screen_frame.width,
        display_height: display.screen_frame.height,
        scale: display.backing_scale,
        pixel_width: display.pixel_width,
        pixel_height: display.pixel_height,
        window_rects: display.window_rects.iter().map(RectDto::from).collect(),
        source_application: session.source_application.clone(),
        guide_hint: session.guide_hint.clone(),
    }
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn start_capture(app: AppHandle) -> Result<CaptureContextDto, String> {
    start_capture_with_mode(app, crate::state::CaptureMode::Screenshot, None)
}

/// `origin_override` lets floating helpers such as the Guide ball report the app
/// that was frontmost before their always-on-top ball took the click, so focus
/// returns to that app instead of raising the please-guide-me library afterward.
#[cfg(not(target_os = "linux"))]
pub(crate) fn start_capture_with_mode(
    app: AppHandle,
    initial_mode: crate::state::CaptureMode,
    origin_override: Option<(u32, Option<String>)>,
) -> Result<CaptureContextDto, String> {
    crate::scroll_capture::ensure_idle(&app)?;
    log::info!("start_capture: beginning capture flow");
    let state = app.state::<AppState>();
    let _start_permit = match state.capture_start.try_begin() {
        Some(permit) => permit,
        None => {
            // The overlay can request its already-created context while the
            // initiating call is still creating/focusing the WebView. Preserve
            // that re-entry, but never start a second native display freeze.
            let capture = state.capture.lock().unwrap();
            if let Some(session) = capture.session.as_ref() {
                log::info!(
                    "start_capture: returning active session during startup capture_id={} overlays={}",
                    session.capture_id,
                    session.overlay_labels.len()
                );
                return Ok(capture_context(session));
            }
            log::warn!("start_capture: ignored concurrent native display freeze request");
            return Err("Screen capture is already starting.".into());
        }
    };
    let _transition = state.library_transition.lock().unwrap();
    // Scrolling capture can take ownership while this call waits for the lock.
    crate::scroll_capture::ensure_idle(&app)?;

    {
        let capture = state.capture.lock().unwrap();
        // The overlay frontend calls start_capture again when it loads; return
        // the existing session context instead of failing.
        if let Some(session) = capture.session.as_ref() {
            log::info!(
                "start_capture: returning active session capture_id={} overlays={}",
                session.capture_id,
                session.overlay_labels.len()
            );
            return Ok(capture_context(session));
        }
        let recording = state.recording.lock().unwrap();
        if recording.is_recording
            || recording.is_paused
            || recording.is_transitioning
            || recording.is_finalizing
            || recording.is_starting
        {
            return Err("A recording session is active.".into());
        }
    }
    {
        let mut context = state.library.lock().unwrap();
        context.library().map_err(|error| error.to_string())?;
    }

    // Pre-flight only after ruling out an existing capture session. The
    // overlay asks for its current context when it mounts (twice under React
    // StrictMode in development), and that re-entry must never touch the
    // system permission request path.
    #[cfg(target_os = "macos")]
    {
        use crate::capture::current::PermissionState;
        match crate::capture::current::check_capture_permission() {
            PermissionState::Authorized => {}
            PermissionState::RestartRequired => {
                let message = "Screen Recording access was granted. Quit and reopen please-guide-me once to finish enabling capture.";
                emit_error(&app, message.into(), Some(RecoveryAction::QuitKiri));
                return Err(message.into());
            }
            PermissionState::SettingsRequired => {
                let message = "Screen Recording is off. Enable please-guide-me in System Settings, then quit and reopen it once.";
                emit_error(&app, message.into(), Some(RecoveryAction::OpenSettings));
                return Err(message.into());
            }
        }
    }

    let (pid, name) = match origin_override {
        Some((pid, name)) => (Some(pid), name),
        None => platform::frontmost_application()
            .map(|(pid, name)| (Some(pid), name))
            .unwrap_or((None, None)),
    };
    let was_kiri_frontmost = pid == Some(std::process::id());
    let hidden_windows = if initial_mode == crate::state::CaptureMode::Guide {
        hide_guide_capture_windows(&app)?
    } else {
        hide_capture_chrome_windows(&app)?
    };

    // Windows acknowledges the hide and flushes DWM instead of guessing how
    // long the native hide animation will take.
    #[cfg(not(windows))]
    std::thread::sleep(std::time::Duration::from_millis(120));

    let display = match capture_backend::capture_active_display() {
        Ok(display) => display,
        Err(error) => {
            restore_capture_origin(&app, &hidden_windows, was_kiri_frontmost, pid);
            let message = format!("Screen capture could not start: {error}");
            log::error!("start_capture: display capture failed: {error}");
            emit_error(&app, message.clone(), None);
            return Err(message);
        }
    };
    log::info!(
        "start_capture: display frozen logical={}x{} pixels={}x{} scale={}",
        display.screen_frame.width,
        display.screen_frame.height,
        display.pixel_width,
        display.pixel_height,
        display.backing_scale
    );

    finish_frozen_capture(
        &app, display, pid, name, was_kiri_frontmost, hidden_windows, initial_mode,
    )
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn start_capture(app: AppHandle) -> Result<CaptureContextDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        start_linux_capture_from_shortcut(app, crate::state::CaptureMode::Screenshot)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
pub(crate) struct LinuxCapturePrep {
    pid: Option<u32>,
    name: Option<String>,
    was_kiri_frontmost: bool,
    hidden_windows: Vec<String>,
}

/// Freeze the display on a worker thread, then create GTK windows on the
/// main thread. Running `start_capture` entirely off-thread panics tao.
#[cfg(target_os = "linux")]
pub(crate) fn start_linux_capture_from_shortcut(
    app: AppHandle,
    initial_mode: crate::state::CaptureMode,
) -> Result<CaptureContextDto, String> {
    log::info!("start_linux_capture_from_shortcut: beginning capture flow");
    let state = app.state::<AppState>();
    if let Some(session) = state.capture.lock().unwrap().session.as_ref() {
        return Ok(capture_context(session));
    }
    let _start_permit = state
        .capture_start
        .try_begin()
        .ok_or("Screen capture is already starting.")?;

    let prep = linux_run_on_main(&app, {
        let app = app.clone();
        move || linux_capture_preflight(&app)
    })?;
    std::thread::sleep(std::time::Duration::from_millis(120));
    let display = match capture_backend::capture_active_display() {
        Ok(display) => display,
        Err(error) => {
            let message = capture_backend::capture_error_message(&error);
            let recovery = capture_backend::needs_portal_authorization(&error)
                .then_some(RecoveryAction::AuthorizeScreenshot);
            log::error!("start_capture: display capture failed: {error}");
            let _ = linux_run_on_main(&app, {
                let app = app.clone();
                let message = message.clone();
                move || {
                    restore_capture_origin(
                        &app,
                        &prep.hidden_windows,
                        prep.was_kiri_frontmost,
                        prep.pid,
                    );
                    emit_error(&app, message, recovery);
                    Ok(())
                }
            });
            return Err(message);
        }
    };
    linux_run_on_main(&app, {
        let app = app.clone();
        move || linux_capture_commit(&app, prep, display, initial_mode)
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_run_on_main<T, F>(app: &AppHandle, task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (sender, receiver) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = sender.send(task());
    })
    .map_err(|error| error.to_string())?;
    receiver
        .recv()
        .map_err(|_| "The Linux UI thread stopped before capture could continue.".to_string())?
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_capture_preflight(app: &AppHandle) -> Result<LinuxCapturePrep, String> {
    crate::scroll_capture::ensure_idle(app)?;
    if crate::capture::linux::is_wayland()
        && app.available_monitors().map_err(|e| e.to_string())?.len() != 1
    {
        return Err("Experimental Wayland capture currently requires one display. Use an X11 session for multiple displays.".into());
    }
    let state = app.state::<AppState>();
    {
        let capture = state.capture.lock().unwrap();
        if capture.session.is_some() {
            return Err("Screen capture is already starting.".into());
        }
        let recording = state.recording.lock().unwrap();
        if recording.is_recording
            || recording.is_paused
            || recording.is_transitioning
            || recording.is_finalizing
            || recording.is_starting
        {
            return Err("A recording session is active.".into());
        }
    }
    {
        let mut context = state.library.lock().unwrap();
        context.library().map_err(|error| error.to_string())?;
    }
    let (pid, name) = platform::frontmost_application()
        .map(|(pid, name)| (Some(pid), name))
        .unwrap_or((None, None));
    let was_kiri_frontmost = pid == Some(std::process::id());
    let hidden_windows = hide_capture_chrome_windows(app)?;
    Ok(LinuxCapturePrep {
        pid,
        name,
        was_kiri_frontmost,
        hidden_windows,
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_capture_commit(
    app: &AppHandle,
    prep: LinuxCapturePrep,
    display: crate::capture::CapturedDisplay,
    initial_mode: crate::state::CaptureMode,
) -> Result<CaptureContextDto, String> {
    let state = app.state::<AppState>();
    let _transition = state.library_transition.lock().unwrap();
    // Recheck after the portal returns, under the same lock as scroll transfer.
    if let Err(error) = crate::scroll_capture::ensure_idle(app) {
        restore_capture_origin(app, &prep.hidden_windows, prep.was_kiri_frontmost, prep.pid);
        return Err(error);
    }
    // A library move can finish while the portal permission dialog is open.
    state
        .library
        .lock()
        .unwrap()
        .library()
        .map_err(|error| error.to_string())?;
    if state.capture.lock().unwrap().session.is_some() {
        restore_capture_origin(app, &prep.hidden_windows, prep.was_kiri_frontmost, prep.pid);
        return Err("Screen capture is already starting.".into());
    }
    let mut display = display;
    let mut monitors = app
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            crate::capture::linux::LinuxMonitorHint {
                pixel_x: f64::from(position.x),
                pixel_y: f64::from(position.y),
                pixel_width: f64::from(size.width),
                pixel_height: f64::from(size.height),
                scale: monitor.scale_factor().max(1.0),
            }
        })
        .collect::<Vec<_>>();
    // Hyprland's own layout is authoritative when GTK/GDK_SCALE disagrees.
    if crate::capture::linux::is_wayland() {
        if let Some(hypr) = crate::capture::linux::hyprland_focused_monitor_hint() {
            monitors.insert(0, hypr);
        }
    }
    for (index, monitor) in monitors.iter().enumerate() {
        log::info!(
            "Linux monitor[{index}]: reported={:.0}x{:.0} at ({:.0},{:.0}) scale={:.2}",
            monitor.pixel_width,
            monitor.pixel_height,
            monitor.pixel_x,
            monitor.pixel_y,
            monitor.scale
        );
    }
    if crate::capture::linux::is_wayland() {
        crate::capture::linux::apply_overlay_geometry(&mut display, &monitors);
    } else if let Err(error) = crate::capture::linux::apply_x11_overlay_geometry(&mut display, &monitors) {
        restore_capture_origin(app, &prep.hidden_windows, prep.was_kiri_frontmost, prep.pid);
        return Err(error.to_string());
    }
    finish_frozen_capture(
        app,
        display,
        prep.pid,
        prep.name,
        prep.was_kiri_frontmost,
        prep.hidden_windows,
        initial_mode,
    )
}

pub(crate) fn finish_frozen_capture(
    app: &AppHandle,
    display: crate::capture::CapturedDisplay,
    pid: Option<u32>,
    name: Option<String>,
    was_kiri_frontmost: bool,
    hidden_windows: Vec<String>,
    initial_mode: crate::state::CaptureMode,
) -> Result<CaptureContextDto, String> {
    log::info!(
        "start_capture: display frozen logical={}x{} pixels={}x{} scale={}",
        display.screen_frame.width,
        display.screen_frame.height,
        display.pixel_width,
        display.pixel_height,
        display.backing_scale
    );

    let capture_id = uuid::Uuid::new_v4();
    let guide_hint = if initial_mode == crate::state::CaptureMode::Guide {
        let guide_state = app.state::<crate::guide::GuideState>();
        crate::guide::capture_hint_for_state(&guide_state)
    } else {
        None
    };
    let context = CaptureContextDto {
        capture_id,
        initial_mode,
        display_width: display.screen_frame.width,
        display_height: display.screen_frame.height,
        scale: display.backing_scale,
        pixel_width: display.pixel_width,
        pixel_height: display.pixel_height,
        window_rects: display.window_rects.iter().map(RectDto::from).collect(),
        source_application: name.clone(),
        guide_hint: guide_hint.clone(),
    };

    let overlay_frame = display.screen_frame;
    let overlay_scale = display.backing_scale;
    log::info!("start_capture: publishing frozen image capture_id={capture_id}");
    let capture_token = {
        let store = app.state::<crate::protocol::ProtocolStore>();
        crate::protocol::set_frozen_png(&store, capture_id, display.png_data.clone())
    };
    log::info!("start_capture: frozen image published capture_id={capture_id}");

    let overlay_label = "overlay".to_string();
    log::info!("start_capture: publishing capture session capture_id={capture_id}");
    {
        let state = app.state::<AppState>();
        let mut capture = state.capture.lock().unwrap();
        capture.session = Some(CaptureSession {
            capture_id,
            initial_mode,
            display,
            source_application: name,
            guide_hint,
            return_pid: pid,
            was_kiri_frontmost,
            hidden_windows,
            overlay_labels: vec![overlay_label.clone()],
            annotation: None,
        });
    }
    log::info!("start_capture: capture session published capture_id={capture_id}");

    log::info!("start_capture: creating overlay window capture_id={capture_id}");
    if let Err(error) = create_overlay_window(app, overlay_frame, overlay_scale, &capture_token) {
        let failed_session = {
            let state = app.state::<AppState>();
            let mut capture = state.capture.lock().unwrap();
            if capture
                .session
                .as_ref()
                .is_some_and(|session| session.capture_id == capture_id)
            {
                capture.session.take()
            } else {
                None
            }
        };
        if let Some(session) = failed_session {
            teardown_cancelled_capture(app, session, false);
        }
        log::error!("start_capture: overlay window creation failed: {error}");
        return Err(error.to_string());
    }
    // Windows needs explicit activation so the overlay receives keyboard
    // input. On macOS, activating please-guide-me here can leave another application's
    // native full-screen Space. The AppKit transient policy orders the overlay
    // above that Space without activation; clicking the overlay then gives it
    // normal interaction focus without a Space switch.
    #[cfg(windows)]
    platform::activate_self();
    log::info!("start_capture: overlay window ready ({overlay_label})");

    Ok(context)
}

/// Hide every please-guide-me surface that must stay out of a screenshot,
/// recording, or OCR capture. The Guide ball floats above other apps, so a
/// plain screenshot that leaves it on screen would bake it into the frozen
/// frame. Guide mode keeps its own lighter path because its card is already
/// hidden before the freeze and is replaced by the new result.
pub(crate) fn hide_capture_chrome_windows(app: &AppHandle) -> Result<Vec<String>, String> {
    let mut hidden = hide_library_windows(app)?;
    let card_was_visible = app
        .get_webview_window("guide-card")
        .is_some_and(|card| card.is_visible().unwrap_or(false));
    if card_was_visible {
        crate::guide::hide_card_for_capture(app);
        hidden.push("guide-card".to_string());
    }
    match hide_guide_capture_windows(app) {
        Ok(guide_hidden) => {
            hidden.extend(guide_hidden);
            Ok(hidden)
        }
        Err(error) => {
            restore_capture_origin(app, &hidden, false, None);
            Err(error)
        }
    }
}

pub(crate) fn hide_guide_capture_windows(app: &AppHandle) -> Result<Vec<String>, String> {
    let mut hidden = Vec::new();
    let Some(ball) = app.get_webview_window("guide-ball") else {
        return Ok(hidden);
    };
    if !ball.is_visible().unwrap_or(false) {
        return Ok(hidden);
    }
    #[cfg(windows)]
    let result = platform::windows::hide_window_for_capture(&ball);
    #[cfg(not(windows))]
    let result = ball.hide().map_err(anyhow::Error::from);
    if let Err(error) = result {
        let message = format!("Screen capture could not start: {error}");
        log::error!("start_capture: hide guide ball failed: {error:#}");
        emit_error(app, message.clone(), None);
        return Err(message);
    }
    hidden.push("guide-ball".to_string());
    Ok(hidden)
}

pub(crate) fn hide_library_windows(app: &AppHandle) -> Result<Vec<String>, String> {
    let mut hidden = Vec::new();
    for (label, window) in app.webview_windows() {
        let is_toast = label == "toast";
        if label.starts_with("library") && window.is_visible().unwrap_or(false) {
            hidden.push(label);
        } else if !is_toast {
            continue;
        }
        #[cfg(windows)]
        let result = platform::windows::hide_window_for_capture(&window);
        #[cfg(not(windows))]
        let result = window.hide().map_err(anyhow::Error::from);
        if let Err(error) = result {
            restore_capture_origin(app, &hidden, false, None);
            let message = format!("Screen capture could not start: {error}");
            log::error!("start_capture: hide window failed: {error:#}");
            emit_error(app, message.clone(), None);
            return Err(message);
        }
        if is_toast {
            // Clear renderer state only after native hiding is synchronized.
            let _ = window.emit("toast-dismiss", ());
        }
    }
    Ok(hidden)
}

pub(crate) fn restore_capture_origin(
    app: &AppHandle,
    hidden_windows: &[String],
    was_kiri_frontmost: bool,
    return_pid: Option<u32>,
) {
    for label in hidden_windows {
        if label == "guide-ball" {
            crate::guide::show_ball_for_restore(app);
            continue;
        }
        if label == "guide-card" {
            crate::guide::show_card_for_restore(app);
            continue;
        }
        if let Some(window) = app.get_webview_window(label) {
            #[cfg(target_os = "linux")]
            platform::linux::show_window_without_activation(app, label);
            #[cfg(windows)]
            {
                // Off the UI thread show() only queues a request. This getter
                // acknowledges it on the same queue before native focus returns
                // to the source, so a delayed show cannot activate please-guide-me afterward.
                match window.show().and_then(|()| window.is_visible()) {
                    Ok(true) => {}
                    Ok(false) => log::warn!(
                        "restore_capture_origin: window remained hidden label={label}"
                    ),
                    Err(_) => log::warn!(
                        "restore_capture_origin: window show acknowledgement failed label={label}"
                    ),
                }
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            let _ = window.show();
            #[cfg(target_os = "linux")]
            let _ = window;
        }
    }

    if was_kiri_frontmost {
        let focus_label = hidden_windows
            .iter()
            .find(|label| label.as_str() == "library")
            .or_else(|| hidden_windows.first());
        if let Some(window) = focus_label.and_then(|label| app.get_webview_window(label)) {
            let _ = window.set_focus();
        }
    } else if let Some(pid) = return_pid {
        // Showing a previously visible please-guide-me window may activate the process on
        // some systems. Restore the original external app after all windows
        // have returned to their pre-capture visibility.
        platform::activate_application(pid);
    }
}

pub(crate) fn create_overlay_window(
    app: &AppHandle,
    screen_frame: Rect,
    backing_scale: f64,
    capture_token: &str,
) -> anyhow::Result<String> {
    let label = "overlay".to_string();
    // Tauri inner_size/position are LOGICAL (points on macOS, DIPs on
    // Windows); the frontend works in display points 1:1.
    let builder = WebviewWindowBuilder::new(
        app,
        label.clone(),
        WebviewUrl::App(format!("index.html?window=overlay&captureToken={capture_token}").into()),
    )
    .title("kiri")
    .inner_size(screen_frame.width, screen_frame.height)
    .position(screen_frame.x, screen_frame.y)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .shadow(false);
    // Tao maps visible GTK windows before applying decorations. Keep the Linux
    // overlay hidden until its borderless geometry and compositor policy are
    // configured, so the first map cannot inherit a window-manager frame offset.
    #[cfg(target_os = "linux")]
    let builder = builder.visible(false);
    // Build visible on macOS: showing a newly created hidden WKWebView can race
    // initialization and leave the page blank.
    log::info!("create_overlay_window: building webview label={label}");
    let window = builder.build()?;
    log::info!("create_overlay_window: webview built label={label}");
    log::info!("create_overlay_window: placing window label={label}");
    if let Err(error) = platform::place_transient_window(&window, screen_frame, backing_scale) {
        let _ = window.close();
        return Err(error.into());
    }
    log::info!("create_overlay_window: window placed label={label}");
    #[cfg(windows)]
    {
        // Display points must map to screen pixels 1:1; the Windows text size
        // setting would otherwise scale the frozen capture by up to 2.25x.
        let display_scale = window.scale_factor().unwrap_or(backing_scale);
        crate::platform::windows::pin_webview_to_display_scale(&window, display_scale);
    }
    log::info!("create_overlay_window: configuring window label={label}");
    platform::configure_transient_window(&window, platform::TransientWindowRole::CaptureOverlay);
    log::info!("create_overlay_window: window configured label={label}");
    #[cfg(target_os = "linux")]
    if let Err(error) = platform::linux::show_capture_overlay(&window, screen_frame) {
        let _ = window.close();
        return Err(error.into());
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        log::info!("create_overlay_window: focusing window label={label}");
        if let Err(error) = window.set_focus() {
            let _ = window.close();
            return Err(error.into());
        }
        log::info!("create_overlay_window: window focused label={label}");
    }
    #[cfg(target_os = "macos")]
    log::info!("create_overlay_window: ordered over active full-screen Space without activation label={label}");
    Ok(label)
}

#[tauri::command]
pub fn cancel_capture(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    // Keep the active capture visible to library migration until its bytes are
    // durably committed. This closes the handoff gap between taking the
    // session and writing the library entry.
    let _transition = state.library_transition.lock().unwrap();
    let session = {
        let mut capture = state.capture.lock().unwrap();
        match capture.session.as_ref() {
            Some(session)
                if session
                    .overlay_labels
                    .iter()
                    .any(|label| label == window.label()) =>
            {
                capture.session.take()
            }
            Some(_) => return Err("Capture command is only available to its overlay.".into()),
            None if window.label() == "overlay" => None,
            None => return Err("Capture command is only available to its overlay.".into()),
        }
    };
    crate::microphone::stop();
    let Some(session) = session else {
        log::info!("cancel_capture: no active session; closing orphan overlay");
        let _ = window.close();
        return Ok(());
    };
    log::info!(
        "cancel_capture: capture_id={} requested",
        session.capture_id
    );
    teardown_cancelled_capture(&app, session, true);
    Ok(())
}

pub(crate) fn teardown_cancelled_capture(
    app: &AppHandle,
    session: CaptureSession,
    close_overlays: bool,
) {
    invalidate_capture_resources(app, &session);
    if close_overlays {
        for label in &session.overlay_labels {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.close();
            }
        }
    }
    restore_capture_origin(
        app,
        &session.hidden_windows,
        session.was_kiri_frontmost,
        session.return_pid,
    );
}

pub(crate) struct CaptureLinkPreparation {
    pub capture_id: uuid::Uuid,
    owner_label: String,
    hidden_overlays: Vec<String>,
}

pub(crate) fn prepare_capture_link(
    owner: &WebviewWindow,
    app: &AppHandle,
    capture_id: uuid::Uuid,
) -> Result<CaptureLinkPreparation, String> {
    let state = app.state::<AppState>();
    let _transition = state.library_transition.lock().unwrap();
    let capture = state.capture.lock().unwrap();
    let session = capture
        .session
        .as_ref()
        .filter(|session| {
            session.capture_id == capture_id
                && session
                    .overlay_labels
                    .iter()
                    .any(|label| label == owner.label())
        })
        .ok_or("The QR request was canceled.")?;
    let mut hidden_overlays: Vec<WebviewWindow> = Vec::new();
    for label in &session.overlay_labels {
        if let Some(window) = app.get_webview_window(label) {
            if window.is_visible().unwrap_or(false) {
                if window.hide().is_err() {
                    for hidden in &hidden_overlays {
                        let _ = hidden.show();
                    }
                    let _ = owner.set_focus();
                    return Err("Could not open this link.".into());
                }
                hidden_overlays.push(window);
            }
        }
    }
    // Restore the pre-capture windows before opening the browser. Doing this
    // after opening would activate the old app over the requested destination.
    restore_capture_origin(
        app,
        &session.hidden_windows,
        session.was_kiri_frontmost,
        session.return_pid,
    );
    Ok(CaptureLinkPreparation {
        capture_id,
        owner_label: owner.label().to_string(),
        hidden_overlays: hidden_overlays
            .into_iter()
            .map(|window| window.label().to_string())
            .collect(),
    })
}

pub(crate) fn finish_capture_link(
    app: &AppHandle,
    prepared: CaptureLinkPreparation,
    opened: bool,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let _transition = state.library_transition.lock().unwrap();
    let mut capture = state.capture.lock().unwrap();
    let session = capture
        .session
        .as_ref()
        .filter(|session| {
            session.capture_id == prepared.capture_id
                && session.overlay_labels.contains(&prepared.owner_label)
        })
        .ok_or("The QR request was canceled.")?;
    if !opened {
        for label in &session.hidden_windows {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.hide();
            }
        }
        for label in prepared.hidden_overlays {
            if session.overlay_labels.contains(&label) {
                if let Some(window) = app.get_webview_window(&label) {
                    let _ = window.show();
                }
            }
        }
        if let Some(owner) = app.get_webview_window(&prepared.owner_label) {
            let _ = owner.set_focus();
        }
        return Ok(());
    }
    let session = capture.session.take().unwrap();
    drop(capture);
    crate::microphone::stop();
    invalidate_capture_resources(app, &session);
    for label in session.overlay_labels {
        state.qr_requests.clear(&label);
        // Keep the hidden IPC owner alive until WebView2 delivers the open
        // response. Its frontend closes it from onOpened after success.
        if label == prepared.owner_label {
            continue;
        }
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.close();
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn open_capture_link(
    owner: &WebviewWindow,
    app: &AppHandle,
    capture_id: uuid::Uuid,
    open_link: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let prepared = prepare_capture_link(owner, app, capture_id)?;
    let result = open_link();
    finish_capture_link(app, prepared, result.is_ok())?;
    result
}

pub(crate) fn invalidate_capture_resources(app: &AppHandle, session: &CaptureSession) {
    let state = app.state::<AppState>();
    for label in &session.overlay_labels {
        state
            .ocr_requests
            .clear_owner(&crate::ocr_controller::OcrRequestOwner {
                label: label.clone(),
                capture_id: session.capture_id,
            });
    }
    crate::protocol::clear_frozen_png_for_capture(
        &app.state::<crate::protocol::ProtocolStore>(),
        session.capture_id,
    );
}
