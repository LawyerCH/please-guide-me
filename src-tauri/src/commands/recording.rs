//! Recording flow, window chrome and control commands.

use super::*;

// ---------------------------------------------------------------------------
// Recording commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRecordingRequest {
    pub region: RectDto,
    pub options: RecordingOptions,
}

#[tauri::command]
pub async fn start_recording_flow(
    app: AppHandle,
    request: StartRecordingRequest,
) -> Result<(), String> {
    crate::scroll_capture::ensure_idle(&app)?;
    // Do not trigger a privacy prompt for stale/direct IPC without a live
    // user-initiated capture session.
    {
        let state = app.state::<AppState>();
        if state.capture.lock().unwrap().session.is_none() {
            return Err("No active capture session.".into());
        }
    }
    {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        context.library().map_err(|error| error.to_string())?;
    }

    crate::microphone::stop();
    let mut options = request.options.normalized();
    let saved_options = options.preferences();
    let gif_quality = if options.output_format == RecordingOutputFormat::Gif {
        // GIF has no audio channel. Keep the saved MP4 preferences intact and
        // disable audio only for this capture session.
        options.captures_system_audio = false;
        options.captures_microphone = false;
        crate::state::load_gif_quality(&app)
    } else {
        GifQuality::default()
    };
    #[cfg(target_os = "linux")]
    {
        // Global input monitoring is separate from the shared-clock Linux
        // audio pipeline.
        options.highlights_clicks = false;
        options.shows_keystrokes = false;
    }
    #[cfg(target_os = "macos")]
    if options.captures_microphone {
        match platform::request_microphone_access() {
            Ok(platform::MicrophoneAccess::Authorized) => {}
            Ok(platform::MicrophoneAccess::Unsupported) => {
                // A stale preference or direct IPC call must not send the
                // macOS 15-only SCK microphone selector on older systems.
                options.captures_microphone = false;
            }
            Ok(platform::MicrophoneAccess::Denied) | Err(_) => {
                let message =
                    "Microphone access is off. Enable please-guide-me in System Settings to record your microphone.";
                emit_error(
                    &app,
                    message.into(),
                    Some(RecoveryAction::OpenMicrophoneSettings),
                );
                return Err(message.into());
            }
        }
    }

    if options.captures_microphone {
        if let Err(error) = crate::microphone::devices::validate_selection(options.microphone_device_id.as_deref()) {
            let notice = recording_start_error_notice(&error.to_string(), false);
            emit_error(&app, notice.clone(), None);
            return Err(notice);
        }
    }

    let (
        screen_frame,
        backing_scale,
        overlay_labels,
        recording_session_id,
    ) = {
        let state = app.state::<AppState>();
        let _transition = state.library_transition.lock().unwrap();
        {
            let mut context = state.library.lock().unwrap();
            context.library().map_err(|error| error.to_string())?;
        }
        let mut capture = state.capture.lock().unwrap();
        let Some(session) = capture.session.take() else {
            return Err("No active capture session.".into());
        };
        drop(capture);
        let completion_monitor = session.overlay_labels.iter().find_map(|label| {
            app.get_webview_window(label)
                .and_then(|window| window.current_monitor().ok().flatten())
        });
        let mut recording = state.recording.lock().unwrap();
        *recording = RecordingFlow {
            session_id: uuid::Uuid::new_v4(),
            return_pid: session.return_pid,
            was_kiri_frontmost: session.was_kiri_frontmost,
            hidden_windows: session.hidden_windows.clone(),
            is_starting: true,
            completion_monitor,
            configuration: Some(RecordingConfiguration {
                display_id: session.display.display_id,
                display_identity: session.display.display_identity.clone(),
                region: Rect::new(
                    request.region.x,
                    request.region.y,
                    request.region.width,
                    request.region.height,
                ),
                screen_frame: session.display.screen_frame,
                backing_scale: session.display.backing_scale,
                options: options.clone(),
                gif_quality,
            }),
            ..Default::default()
        };
        emit_recording_state(&app, &recording);
        invalidate_capture_resources(&app, &session);
        (
            session.display.screen_frame,
            session.display.backing_scale,
            session.overlay_labels,
            recording.session_id,
        )
    };

    let region = request.region.clone();
    let uses_countdown = options.uses_countdown;
    let present_recording_ui = {
        let app = app.clone();
        let overlay_labels = overlay_labels.clone();
        move || -> Result<(), String> {
            for label in &overlay_labels {
                if let Some(window) = app.get_webview_window(label) {
                    #[cfg(target_os = "linux")]
                    platform::linux::hide_window_for_capture(&window)
                        .map_err(|error| error.to_string())?;
                    let _ = window.close();
                }
            }
            if uses_countdown {
                create_countdown_window(&app, screen_frame, backing_scale, &region)?;
            }
            Ok(())
        }
    };
    #[cfg(target_os = "linux")]
    if let Err(error) = linux_run_on_main(&app, present_recording_ui) {
        // Hide failure must not leave an armed recorder or stale overlay. The
        // session ID prevents a late failure from cancelling a replacement.
        for label in &overlay_labels {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.close();
            }
        }
        let still_current = app
            .state::<AppState>()
            .recording
            .lock()
            .unwrap()
            .pending_start_is_current(recording_session_id);
        if still_current {
            let _ = cancel_recording_flow(app.clone(), recording_session_id).await;
            emit_error(&app, "Could not start screen recording.".into(), None);
        }
        return Err(error);
    }
    #[cfg(not(target_os = "linux"))]
    present_recording_ui()?;

    {
        let state = app.state::<AppState>();
        let mut saved = state.saved_recording_options.lock().unwrap();
        match crate::state::save_recording_options(&app, &saved_options) {
            Ok(()) => *saved = saved_options,
            Err(error) => log::warn!("Could not save recording preferences: {error}"),
        }
    }

    if !options.uses_countdown {
        // No countdown requested: start recording immediately.
        return begin_recording(app, Some(recording_session_id)).await;
    }

    // React reveals/focuses the window after mounting its controls. Do not
    // spend the three-second interval loading a hidden/lazy WebView.
    Ok(())
}

pub(crate) fn create_countdown_window(
    app: &AppHandle,
    screen_frame: Rect,
    backing_scale: f64,
    region: &RectDto,
) -> Result<(), String> {
    let label = "countdown".to_string();
    let session_id = app.state::<AppState>().recording.lock().unwrap().session_id;
    let region_screen = Rect::new(
        screen_frame.x + region.x,
        screen_frame.y + region.y,
        region.width,
        region.height,
    );
    log::info!(
        "create countdown window: screen_frame=({:.0},{:.0}) region=({:.0},{:.0}) → window at ({:.0},{:.0} {:.0}x{:.0})",
        screen_frame.x,
        screen_frame.y,
        region.x,
        region.y,
        region_screen.x,
        region_screen.y,
        region_screen.width,
        region_screen.height,
    );
    let builder = WebviewWindowBuilder::new(
        app,
        label.clone(),
        WebviewUrl::App(format!("index.html?window=countdown&session={session_id}").into()),
    )
    .title("kiri")
    // Cover the whole display so the countdown badge is centered on the
    // SCREEN, not on the selected region (the user's expectation).
    .inner_size(screen_frame.width, screen_frame.height)
    .position(screen_frame.x, screen_frame.y)
    .visible(false)
    .focused(false)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false);
    let window = match builder.build() {
        Ok(window) => window,
        Err(error) => {
            reset_recording_session(app);
            return Err(error.to_string());
        }
    };
    if let Err(error) = platform::place_transient_window(&window, screen_frame, backing_scale) {
        let _ = window.close();
        reset_recording_session(app);
        return Err(error.to_string());
    }
    #[cfg(target_os = "linux")]
    platform::configure_transient_window(
        &window,
        platform::TransientWindowRole::RecordingCountdown,
    );
    Ok(())
}

#[tauri::command]
pub async fn recording_countdown_ready(
    app: AppHandle,
    window: WebviewWindow,
    session_id: uuid::Uuid,
) -> Result<(), String> {
    if window.label() != "countdown" {
        return Err("Only the countdown can present itself.".into());
    }
    let configuration = {
        let state = app.state::<AppState>();
        let recording = state.recording.lock().unwrap();
        if !recording.pending_start_is_current(session_id) || recording.startup_token.is_some() {
            return Err("The recording countdown is no longer active.".into());
        }
        recording.configuration.clone().unwrap()
    };
    platform::place_transient_window(
        &window,
        configuration.screen_frame,
        configuration.backing_scale,
    )
    .map_err(|error| error.to_string())?;
    platform::set_window_capture_excluded(&app, "countdown", true);
    platform::configure_transient_window(
        &window,
        platform::TransientWindowRole::RecordingCountdown,
    );
    #[cfg(target_os = "linux")]
    linux_run_on_main(&app, move || {
        platform::linux::show_recording_countdown(&window).map_err(|error| error.to_string())
    })?;
    #[cfg(not(target_os = "linux"))]
    {
        window.show().map_err(|error| error.to_string())?;
        window.set_focus().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_recording_state(app: AppHandle) -> crate::state::RecordingStateDto {
    let state = app.state::<AppState>();
    let recording = state.recording.lock().unwrap();
    crate::state::recording_state(&recording)
}

#[tauri::command]
pub async fn cancel_recording_flow(app: AppHandle, session_id: uuid::Uuid) -> Result<(), String> {
    let abandoned = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if !recording.pending_start_is_current(session_id) {
            return Ok(());
        }
        let abandoned = recording.take_and_reset();
        emit_recording_state(&app, &recording);
        abandoned
    };
    let return_pid = abandoned.return_pid;
    let was_kiri_frontmost = abandoned.was_kiri_frontmost;
    cleanup_abandoned_recording(&app, abandoned);
    if !was_kiri_frontmost {
        if let Some(pid) = return_pid {
            platform::activate_application(pid);
        }
    }
    Ok(())
}

pub(crate) fn close_recording_windows(app: &AppHandle) {
    for label in ["countdown", "control-panel", "recording-region", "ripple", "keys"] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.close();
        }
    }
    #[cfg(target_os = "linux")]
    platform::linux_recording_indicator::disarm_recording_feedback();
}

pub(crate) fn stop_click_monitor(app: &AppHandle) {
    let monitor = {
        let state = app.state::<AppState>();
        let monitor = state.click_monitor.lock().unwrap().take();
        monitor
    };
    if let Some(monitor) = monitor {
        monitor.stop();
    }
}

pub(crate) fn stop_key_monitor(app: &AppHandle) {
    let monitor = {
        let state = app.state::<AppState>();
        let monitor = state.key_monitor.lock().unwrap().take();
        monitor
    };
    if let Some(monitor) = monitor {
        monitor.stop();
    }
}

pub(crate) fn discard_active_recording(mut active: ActiveRecording) {
    if let Some(mut recorder) = active.recorder.take() {
        let _ = recorder.stop();
    }
    if let Some(encoder) = active.encoder.take() {
        encoder.cancel();
    }
}

pub(crate) fn cleanup_abandoned_recording(app: &AppHandle, abandoned: RecordingFlow) {
    if !abandoned.hidden_windows.is_empty() {
        restore_capture_origin(app, &abandoned.hidden_windows, false, None);
    }
    crate::recording_annotations::close_session(abandoned.ink);
    stop_click_monitor(app);
    stop_key_monitor(app);
    close_recording_windows(app);
    if let Some(active) = abandoned.active {
        discard_active_recording(active);
    }
    for path in abandoned.segments {
        let _ = std::fs::remove_file(path);
    }
}

/// Aborts a recording and returns every session-owned resource to idle so no
/// spinner, overlay, click monitor, encoder, or partial segment survives.
pub(crate) fn reset_recording_session(app: &AppHandle) {
    let abandoned = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        let abandoned = recording.take_and_reset();
        emit_recording_state(app, &recording);
        abandoned
    };
    cleanup_abandoned_recording(app, abandoned);
}

pub(crate) fn take_completed_recording_segments(app: &AppHandle) -> Vec<PathBuf> {
    let state = app.state::<AppState>();
    let mut recording = state.recording.lock().unwrap();
    recording.take_completed_segments()
}

/// Imports every segment that was completed before the active segment failed.
/// `finalize_recording` removes source files only after the library import is
/// durable; on an import failure the valid temporary files remain intact for
/// recovery instead of being erased by the generic session reset.
pub(crate) fn recover_completed_recording(
    app: &AppHandle,
    completed_segments: Vec<PathBuf>,
) -> Result<bool, String> {
    if completed_segments.is_empty() {
        return Ok(false);
    }
    finalize_recording(
        app,
        completed_segments,
        RecordingOutputFormat::Mp4,
        false,
        None,
    )
    .map(|_| true)
    .map_err(|error| error.to_string())
}

/// Resets only the startup task that still owns this session. A late download
/// failure from a cancelled task must not tear down a replacement recording.
pub(crate) fn reset_startup_if_current(app: &AppHandle, token: uuid::Uuid) -> bool {
    let abandoned = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        let abandoned = recording.take_if_startup_is_current(token);
        if abandoned.is_some() {
            emit_recording_state(app, &recording);
        }
        abandoned
    };
    if let Some(abandoned) = abandoned {
        cleanup_abandoned_recording(app, abandoned);
        true
    } else {
        false
    }
}

pub(crate) fn show_recording_startup_failure(app: &AppHandle, token: uuid::Uuid, message: String, recovery: Option<crate::state::RecoveryAction>) -> bool {
    let monitor = app.state::<AppState>().recording.lock().unwrap().completion_monitor.clone();
    if !reset_startup_if_current(app, token) { return false; }
    emit_error(app, message.clone(), recovery);
    let mut preview = CompletionPreviewDto::processing(
        uuid::Uuid::new_v4().to_string(), "video", &message,
        "Check recording options and try again. If it still fails, copy info from Settings → About.",
    );
    preview.phase = "failed".into();
    show_completion_preview(app, &preview, monitor);
    true
}

pub(crate) fn startup_is_current(app: &AppHandle, token: uuid::Uuid) -> bool {
    let state = app.state::<AppState>();
    let recording = state.recording.lock().unwrap();
    recording.startup_is_current(token)
}

pub(crate) fn recover_failed_resume(app: &AppHandle) {
    let stale_active = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        let stale_active = recording.recover_failed_resume();
        emit_recording_state(app, &recording);
        stale_active
    };
    if let Some(active) = stale_active {
        discard_active_recording(active);
    }
}

pub(crate) fn create_control_panel(
    app: &AppHandle,
    configuration: &RecordingConfiguration,
    session_id: uuid::Uuid,
) -> Result<(), String> {
    let region = recording_region_frame(configuration);
    let frame = crate::core::recording_controls::controls_frame(
        configuration.screen_frame, region, (296.0, 52.0), None,
    );
    let panel = WebviewWindowBuilder::new(
        app,
        "control-panel".to_string(),
        WebviewUrl::App(format!("index.html?window=control-panel&session={session_id}").into()),
    )
    .title("kiri")
    .inner_size(frame.width, frame.height)
    .position(frame.x, frame.y)
    .visible(false)
    .focused(false)
    .focusable(cfg!(target_os = "linux"))
    .accept_first_mouse(true)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .build()
    .map_err(|e| e.to_string())?;
    if let Err(error) =
        platform::place_transient_window(&panel, frame, configuration.backing_scale)
    {
        let _ = panel.close();
        return Err(error.to_string());
    }
    platform::set_window_capture_excluded(app, "control-panel", true);
    // macOS transient policy orders the window front. Apply it only after
    // the renderer has measured its translated controls, immediately below.
    Ok(())
}

pub(crate) fn recording_region_frame(configuration: &RecordingConfiguration) -> Rect {
    Rect::new(configuration.screen_frame.x + configuration.region.x,
        configuration.screen_frame.y + configuration.region.y,
        configuration.region.width, configuration.region.height)
}

#[tauri::command]
pub fn position_recording_controls(
    app: AppHandle, window: WebviewWindow, session_id: uuid::Uuid,
    width: f64, height: f64, content_scale: f64, preserve_position: bool,
    expand_up: Option<bool>,
) -> Result<RecordingControlsLayout, String> {
    if window.label() != "control-panel" {
        return Err("This command is unavailable from this window.".into());
    }
    if !width.is_finite() || !height.is_finite() || !content_scale.is_finite()
        || !(96.0..=900.0).contains(&width) || !(40.0..=196.0).contains(&height)
        || !(0.5..=8.0).contains(&content_scale) {
        return Err("Invalid recording control dimensions.".into());
    }
    let configuration = {
        let state = app.state::<AppState>();
        let recording = state.recording.lock().unwrap();
        if recording.session_id != session_id || recording.is_finalizing {
            return Err("This recording is no longer active.".into());
        }
        recording.configuration.clone().ok_or("This recording is no longer active.")?
    };
    // Native monitor/window calls can dispatch to the UI thread; never keep
    // the recording mutex while waiting for them.
    let monitor = if preserve_position {
        window.current_monitor().ok().flatten()
    } else {
        app.available_monitors().ok().and_then(|monitors| monitors.into_iter().find(|monitor| {
            let p = monitor.position(); let s = monitor.size();
            crate::core::recording_controls::monitor_contains_screen(
                configuration.screen_frame, configuration.backing_scale,
                Rect::new(f64::from(p.x), f64::from(p.y), f64::from(s.width), f64::from(s.height)),
                monitor.scale_factor(),
            )
        }))
    };
    let scale = monitor.as_ref().map(Monitor::scale_factor).unwrap_or(configuration.backing_scale);
    let work_area = monitor.as_ref().map(|monitor| {
        let area = monitor.work_area();
        Rect::new(f64::from(area.position.x) / scale, f64::from(area.position.y) / scale,
            f64::from(area.size.width) / scale, f64::from(area.size.height) / scale)
    }).unwrap_or(configuration.screen_frame);
    // WebView2 may include accessibility text scaling in its CSS pixel ratio.
    // Measure rendered content, rather than assuming it equals monitor DPI.
    let logical_size = (width * content_scale / scale, height * content_scale / scale);
    let (preferred, anchor_bottom) = if preserve_position {
        let position = window.outer_position().map_err(|error| error.to_string())?;
        let size = window.outer_size().map_err(|error| error.to_string())?;
        let current = Rect::new(f64::from(position.x) / scale, f64::from(position.y) / scale,
            f64::from(size.width) / scale, f64::from(size.height) / scale);
        let (origin, up) = crate::core::recording_controls::resize_at_controls(
            work_area, current, logical_size, expand_up,
        );
        (Some(origin), Some(up))
    } else { (None, None) };
    #[cfg(target_os = "linux")]
    let (frame, show_controls) = {
        let _ = (work_area, preferred);
        if platform::linux_recording_indicator::window_positions_are_applied() {
            match crate::core::recording_controls::controls_frame_outside_capture(
                configuration.screen_frame,
                recording_region_frame(&configuration),
                logical_size,
            ) {
                Some(frame) => (frame, true),
                None => (Rect::new(0.0, 0.0, logical_size.0, logical_size.1), false),
            }
        } else {
            (Rect::new(0.0, 0.0, logical_size.0, logical_size.1), false)
        }
    };
    #[cfg(not(target_os = "linux"))]
    let (frame, show_controls) = (
        crate::core::recording_controls::controls_frame(
            work_area,
            recording_region_frame(&configuration),
            logical_size,
            preferred,
        ),
        true,
    );
    if !show_controls {
        let _ = window.hide();
        let margin = 8.0_f64.min(work_area.width / 4.0).min(work_area.height / 4.0);
        return Ok(RecordingControlsLayout {
            max_width: ((work_area.width - margin * 2.0).max(1.0) * scale / content_scale).floor(),
            movable: false,
            expand_up: false,
        });
    }
    #[cfg(target_os = "macos")]
    {
        // Tao converts physical positions using the window's current scale,
        // which may still belong to the display we are moving away from.
        window.set_position(tauri::LogicalPosition::new(frame.x, frame.y)).map_err(|error| error.to_string())?;
        window.set_size(tauri::LogicalSize::new(frame.width, frame.height)).map_err(|error| error.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        window.set_position(tauri::PhysicalPosition::new((frame.x * scale).round() as i32,
            (frame.y * scale).round() as i32)).map_err(|error| error.to_string())?;
        window.set_size(tauri::PhysicalSize::new((frame.width * scale).round() as u32,
            (frame.height * scale).round() as u32)).map_err(|error| error.to_string())?;
    }
    let present = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if recording.session_id != session_id || recording.is_finalizing {
            return Err("This recording is no longer active.".into());
        }
        recording.ink.set_controls(frame, scale);
        recording.claim_controls_presentation(session_id)
    };
    if present {
        platform::show_window_without_activation(&app, "control-panel",
            platform::TransientWindowRole::RecordingControls);
    }
    let margin = 8.0_f64.min(work_area.width / 4.0).min(work_area.height / 4.0);
    Ok(RecordingControlsLayout {
        max_width: ((work_area.width - margin * 2.0).max(1.0) * scale / content_scale).floor(),
        movable: cfg!(not(target_os = "linux")),
        expand_up: anchor_bottom.unwrap_or_else(||
            crate::core::recording_controls::expand_controls_up(work_area, frame)),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingControlsLayout {
    max_width: f64,
    expand_up: bool,
    /// Linux keeps the bar outside the encoded region, so it cannot be dragged
    /// into the selection. Other platforms preserve the current drag.
    movable: bool,
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn create_recording_region(app: &AppHandle, configuration: &RecordingConfiguration) -> Result<(), String> {
    #[cfg(windows)]
    {
        // Before Windows 10 2004, EXCLUDEFROMCAPTURE behaves like MONITOR,
        // which would black out a full transparent region window in video.
        // Keep the OS indicator on those systems instead of obscuring footage.
        use windows::Wdk::System::SystemServices::RtlGetVersion;
        use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
        let mut version = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        if unsafe { RtlGetVersion(&mut version) }.is_err() || version.dwBuildNumber < 19041 {
            return Ok(());
        }
    }
    let frame = recording_region_frame(configuration);
    let window = WebviewWindowBuilder::new(app, "recording-region",
        WebviewUrl::App("index.html?window=recording-region".into()))
        .title("kiri").inner_size(frame.width, frame.height).position(frame.x, frame.y)
        .visible(false).focused(false).focusable(false).decorations(false)
        .transparent(true).always_on_top(true).skip_taskbar(true).shadow(false).build()
        .map_err(|error| error.to_string())?;
    let prepare = || -> Result<(), String> {
        platform::place_transient_window(&window, frame, configuration.backing_scale).map_err(|error| error.to_string())?;
        #[cfg(windows)]
        {
            window.set_content_protected(true).map_err(|error| error.to_string())?;
            platform::windows::pin_webview_to_display_scale(&window, configuration.backing_scale);
        }
        window.set_ignore_cursor_events(true).map_err(|error| error.to_string())?;
        platform::configure_transient_window(&window, platform::TransientWindowRole::RecordingRegion);
        window.show().map_err(|error| error.to_string())
    };
    if let Err(error) = prepare() { let _ = window.close(); return Err(error); }
    Ok(())
}

pub(crate) fn create_ripple_window(
    app: &AppHandle,
    configuration: &RecordingConfiguration,
) -> Result<(), String> {
    let region = configuration.region;
    let frame = configuration.screen_frame;
    let ripple = WebviewWindowBuilder::new(
        app,
        "ripple".to_string(),
        WebviewUrl::App("index.html?window=ripple".into()),
    )
    .title("kiri")
    .inner_size(region.width, region.height)
    .position(frame.x + region.x, frame.y + region.y)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .focused(false)
    .skip_taskbar(true)
    .shadow(false)
    .build()
    .map_err(|e| e.to_string())?;
    let ripple_frame = Rect::new(
        frame.x + region.x,
        frame.y + region.y,
        region.width,
        region.height,
    );
    if let Err(error) =
        platform::place_transient_window(&ripple, ripple_frame, configuration.backing_scale)
    {
        let _ = ripple.close();
        return Err(error.to_string());
    }
    platform::configure_transient_window(&ripple, platform::TransientWindowRole::ClickRipple);
    platform::set_window_click_through(app, "ripple");
    Ok(())
}

/// Passive keystroke overlay over the recording region. Like the ripple it
/// is not excluded from capture, so the keys shown on screen are recorded.
pub(crate) fn create_keys_window(
    app: &AppHandle,
    configuration: &RecordingConfiguration,
) -> Result<(), String> {
    let region = configuration.region;
    let frame = configuration.screen_frame;
    let keys = WebviewWindowBuilder::new(
        app,
        "keys".to_string(),
        WebviewUrl::App("index.html?window=keys".into()),
    )
    .title("kiri")
    .inner_size(region.width, region.height)
    .position(frame.x + region.x, frame.y + region.y)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .focused(false)
    .focusable(false)
    .skip_taskbar(true)
    .shadow(false)
    .build()
    .map_err(|e| e.to_string())?;
    let keys_frame = Rect::new(
        frame.x + region.x,
        frame.y + region.y,
        region.width,
        region.height,
    );
    if let Err(error) =
        platform::place_transient_window(&keys, keys_frame, configuration.backing_scale)
    {
        let _ = keys.close();
        return Err(error.to_string());
    }
    platform::configure_transient_window(&keys, platform::TransientWindowRole::KeystrokeOverlay);
    platform::set_window_click_through(app, "keys");
    Ok(())
}
