//! Recorder/encoder startup, channel setup, and the begin-recording command.

use super::*;

pub(crate) struct StartedRecorder {
    pub(crate) recorder: Box<dyn crate::capture::PlatformRecorder + Send>,
    system_audio_spec: Option<crate::record::AudioSpec>,
    microphone_spec: Option<crate::record::AudioSpec>,
}

pub(crate) struct RecorderSenders {
    pub(crate) video: crate::capture::VideoFrameSender,
    system_audio: Option<crate::record::AudioChunkSender>,
    microphone: Option<crate::record::AudioChunkSender>,
}

pub(crate) struct EncoderReceivers {
    video: mpsc::Receiver<Vec<u8>>,
    system_audio: Option<crate::record::AudioChunkReceiver>,
    microphone: Option<crate::record::AudioChunkReceiver>,
}

pub(crate) fn recording_channels(options: RecordingOptions) -> (RecorderSenders, EncoderReceivers) {
    let (video_tx, video_rx) = mpsc::sync_channel(crate::capture::VIDEO_FRAME_QUEUE_CAPACITY);
    let (audio_tx, audio_rx) = (options.captures_system_audio && !cfg!(target_os = "linux"))
        .then(crate::record::bounded_audio_channel)
        .map(|(tx, rx)| (Some(tx), Some(rx)))
        .unwrap_or((None, None));
    let (mic_tx, mic_rx) = (options.captures_microphone && !cfg!(target_os = "linux"))
        .then(crate::record::bounded_audio_channel)
        .map(|(tx, rx)| (Some(tx), Some(rx)))
        .unwrap_or((None, None));
    (
        RecorderSenders {
            video: video_tx,
            system_audio: audio_tx,
            microphone: mic_tx,
        },
        EncoderReceivers {
            video: video_rx,
            system_audio: audio_rx,
            microphone: mic_rx,
        },
    )
}

pub(crate) fn recording_encoder_error_notice(error: &str) -> String {
    if error.contains(crate::microphone::devices::SELECTED_UNAVAILABLE) {
        return crate::microphone::devices::SELECTED_UNAVAILABLE.into();
    }
    #[cfg(target_os = "linux")]
    for message in [
        crate::linux_audio::AUDIO_UNAVAILABLE,
        crate::linux_audio::MICROPHONE_UNAVAILABLE,
        crate::linux_audio::AUDIO_RECORDING_FAILED,
    ] {
        if error.contains(message) {
            return message.into();
        }
    }
    let _ = error;
    "Could not start the video encoder.".into()
}

pub(crate) fn recording_start_error_notice(error: &str, resuming: bool) -> String {
    if error.contains(crate::microphone::devices::SELECTED_UNAVAILABLE) {
        return crate::microphone::devices::SELECTED_UNAVAILABLE.into();
    }
    // Only known recovery guidance crosses the public notice boundary;
    // arbitrary native errors can contain implementation details.
    #[cfg(target_os = "macos")]
    if matches!(
        error,
        "The selected display geometry changed. Start a new capture before recording."
            | "The selected display is no longer available. Start a new capture."
    ) {
        return if resuming {
            "The selected display changed or is no longer available. Stop and save the paused recording, then start a new capture.".into()
        } else {
            error.to_string()
        };
    }
    match error {
        "No system-audio output device is available." => "No system-audio output device is available.".into(),
        "No microphone input device is available." => "No microphone input device is available.".into(),
        "The selected display changed or is no longer uniquely available. Select it again."
        | "The selected display is no longer available. Select it again."
        | "The selected display is ambiguous. Select it again."
        | "The selected display identity is unavailable. Select it again." => {
            if resuming {
                "The selected display changed or is no longer available. Stop and save the paused recording, then start a new capture.".into()
            } else {
                "The selected display is no longer available. Start a new capture.".into()
            }
        }
        _ => "Could not start screen recording.".into(),
    }
}

pub(crate) fn start_recorder(
    app: &AppHandle,
    configuration: &RecordingConfiguration,
    session_id: uuid::Uuid,
    senders: RecorderSenders,
) -> Result<StartedRecorder, String> {
    #[cfg(any(windows, target_os = "linux"))]
    let _ = (app, session_id);
    #[cfg(target_os = "macos")]
    let ripple_excepted = ["ripple", "keys"]
        .into_iter()
        .filter_map(|label| platform::window_capture_id(app, label))
        .collect::<Vec<_>>();
    #[cfg(target_os = "macos")]
    {
        let recorder = crate::capture::macos::MacRecordingSession::start(
            configuration.display_id,
            configuration.screen_frame,
            configuration.region,
            configuration.backing_scale,
            configuration.options.clone(),
            &ripple_excepted,
            crate::recording_annotations::capture_window_id(app, session_id),
            senders.video,
            senders.system_audio,
            senders.microphone,
        )
        .map_err(|e| e.to_string())?;
        crate::recording_annotations::check_capture(app, session_id, recorder.ink_included);
        let float_audio = crate::record::AudioSpec {
            sample_rate: 48_000,
            channels: 2,
            format: crate::record::AudioSampleFormat::F32,
        };
        Ok(StartedRecorder {
            recorder: Box::new(recorder),
            system_audio_spec: configuration
                .options
                .captures_system_audio
                .then_some(float_audio),
            microphone_spec: configuration
                .options
                .captures_microphone
                .then_some(float_audio),
        })
    }
    #[cfg(windows)]
    {
        let display_identity = configuration.display_identity.as_ref().ok_or_else(|| {
            "The selected display identity is unavailable. Select it again.".to_string()
        })?;
        let recorder = crate::capture::windows::WindowsRecorder::start(
            display_identity,
            configuration.region,
            configuration.backing_scale,
            configuration.options.clone(),
            senders.video,
            senders.system_audio,
            senders.microphone,
        )
        .map_err(|e| e.to_string())?;
        let system_audio_spec = recorder.system_audio_spec();
        let microphone_spec = recorder.microphone_spec();
        Ok(StartedRecorder {
            recorder: Box::new(recorder),
            system_audio_spec,
            microphone_spec,
        })
    }
    #[cfg(target_os = "linux")]
    {
        let recorder = crate::capture::linux::LinuxRecorder::start(
            configuration
                .display_identity
                .clone()
                .ok_or("The captured Linux display could not be identified.")?,
            configuration.region,
            configuration.backing_scale,
            configuration.options.clone(),
            senders.video,
            senders.system_audio,
            senders.microphone,
        )
        .map_err(|e| e.to_string())?;
        Ok(StartedRecorder {
            recorder: Box::new(recorder),
            system_audio_spec: configuration.options.captures_system_audio
                .then_some(crate::linux_audio::AUDIO_SPEC),
            microphone_spec: configuration.options.captures_microphone
                .then_some(crate::linux_audio::AUDIO_SPEC),
        })
    }
}

pub(crate) fn start_encoder(
    prepared: &PreparedEncoder,
    configuration: &RecordingConfiguration,
    out_path: PathBuf,
    receivers: EncoderReceivers,
    recorder: &StartedRecorder,
) -> Result<crate::record::SegmentEncoder, String> {
    let width = crate::core::policy::RecordingPolicy::pixel_dimension(
        configuration.region.width,
        configuration.backing_scale,
    );
    let height = crate::core::policy::RecordingPolicy::pixel_dimension(
        configuration.region.height,
        configuration.backing_scale,
    );
    let encoder_config = crate::record::EncoderConfig {
        width,
        height,
        fps: crate::core::policy::RecordingPolicy::FRAMES_PER_SECOND,
        bitrate: crate::record::bitrate_for(width, height),
        audio: recorder.system_audio_spec,
        mic: recorder.microphone_spec,
        #[cfg(target_os = "linux")]
        microphone_device_id: configuration.options.microphone_device_id.clone(),
    };
    match prepared {
        #[cfg(target_os = "macos")]
        PreparedEncoder::MacosNative => {
            log::info!(
                "start_encoder: AVFoundation H.264 {}x{}@{}, audio={}, mic={}",
                encoder_config.width,
                encoder_config.height,
                encoder_config.fps,
                encoder_config.audio.is_some(),
                encoder_config.mic.is_some(),
            );
            crate::record::SegmentEncoder::start_macos_native(
                &encoder_config,
                out_path,
                receivers.video,
                receivers.system_audio,
                receivers.microphone,
            )
            .map_err(|e| e.to_string())
        }
        #[cfg(windows)]
        PreparedEncoder::WindowsNative => {
            log::info!(
                "start_encoder: Windows Media Foundation H.264 {}x{}@{}, audio={}, mic={}",
                encoder_config.width,
                encoder_config.height,
                encoder_config.fps,
                encoder_config.audio.is_some(),
                encoder_config.mic.is_some(),
            );
            crate::record::SegmentEncoder::start_windows_native(
                &encoder_config,
                out_path,
                receivers.video,
                receivers.system_audio,
                receivers.microphone,
            )
            .map_err(|e| e.to_string())
        }
        #[cfg(target_os = "linux")]
        PreparedEncoder::LinuxNative => {
            log::info!(
                "start_encoder: Linux GStreamer H.264 {}x{}@{}, audio={}, mic={}",
                encoder_config.width,
                encoder_config.height,
                encoder_config.fps,
                encoder_config.audio.is_some(),
                encoder_config.mic.is_some(),
            );
            crate::record::SegmentEncoder::start_linux_native(
                &encoder_config,
                out_path,
                receivers.video,
                receivers.system_audio,
                receivers.microphone,
            )
            .map_err(|e| e.to_string())
        }
    }
}

pub(crate) enum PreparedEncoder {
    #[cfg(target_os = "macos")]
    MacosNative,
    #[cfg(windows)]
    WindowsNative,
    #[cfg(target_os = "linux")]
    LinuxNative,
}

pub(crate) async fn prepare_encoder(
    _app: AppHandle,
    _output_format: RecordingOutputFormat,
) -> Result<PreparedEncoder, String> {
    #[cfg(windows)]
    {
        let _ = (_app, _output_format);
        return Ok(PreparedEncoder::WindowsNative);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (_app, _output_format);
        Ok(PreparedEncoder::MacosNative)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (_app, _output_format);
        Ok(PreparedEncoder::LinuxNative)
    }
}

pub(crate) fn spawn_recording_clock(app: &AppHandle, session_id: uuid::Uuid) {
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if let Err(error) = stop_failed_recording(&handle, session_id) {
            log::error!("recording: failed session cleanup: {error}");
        }
        let should_continue = {
            let state = handle.state::<AppState>();
            let recording = state.recording.lock().unwrap();
            if recording.session_id != session_id
                || recording.configuration.is_none()
                || recording.is_finalizing
            {
                false
            } else if recording.is_recording && !recording.is_paused {
                emit_recording_state(&handle, &recording);
                true
            } else {
                // Keep the one session clock alive across pause/resume
                // transitions; paused time is excluded by recording_state().
                true
            }
        };
        if !should_continue {
            break;
        }
        crate::recording_annotations::watchdog(&handle, session_id);
    });
}

#[tauri::command]
pub async fn begin_recording(app: AppHandle, session_id: Option<uuid::Uuid>) -> Result<(), String> {
    log::info!("begin_recording: called");
    let (startup_token, configuration, session_id) = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if session_id.is_some_and(|id| !recording.pending_start_is_current(id)) {
            return Ok(());
        }
        if recording.is_recording || recording.is_paused {
            return Ok(());
        }
        let Some(configuration) = recording.configuration.clone() else {
            return Err("No recording configuration.".into());
        };
        let Some(token) = recording.claim_startup() else {
            // Another begin request already owns this session, or the flow is
            // transitioning/finalizing. Treat duplicate IPC as idempotent.
            return Ok(());
        };
        emit_recording_state(&app, &recording);
        (token, configuration, recording.session_id)
    };

    // Claim first: a late completion from an old WebView cannot close the
    // countdown belonging to a newer recording.
    let present_controls = {
        let app = app.clone();
        let configuration = configuration.clone();
        move || -> Result<(), String> {
            if let Some(window) = app.get_webview_window("countdown") {
                #[cfg(target_os = "linux")]
                platform::linux::hide_window_for_capture(&window)
                    .map_err(|error| error.to_string())?;
                let _ = window.close();
            }
            #[cfg(target_os = "linux")]
            if let Some(window) = app.get_webview_window("toast") {
                platform::linux::hide_window_for_capture(&window)
                    .map_err(|error| error.to_string())?;
            }
            #[cfg(not(target_os = "linux"))]
            {
                if let Err(error) = create_recording_region(&app, &configuration) {
                    log::warn!("recording region indicator unavailable: {error}");
                }
                create_control_panel(&app, &configuration, session_id)?;
            }
            #[cfg(target_os = "linux")]
            {
                // The crop cannot exclude please-guide-me windows. Show the same controls
                // and outline only when they sit outside the selection.
                let region = recording_region_frame(&configuration);
                let plan = crate::core::recording_controls::linux_recording_indicator(
                    configuration.screen_frame,
                    region,
                    platform::linux_recording_indicator::window_positions_are_applied(),
                );
                if matches!(plan, crate::core::recording_controls::LinuxRecordingIndicator::OnScreen { controls: true, .. }) {
                    if let Err(error) = create_control_panel(&app, &configuration, session_id) {
                        log::warn!("recording controls unavailable: {error}");
                    } else if let Some(window) = app.get_webview_window("control-panel") {
                        if let Err(error) = platform::linux::hide_window_for_capture(&window) {
                            log::warn!("recording controls stayed visible and were closed: {error}");
                            let _ = window.close();
                        }
                    }
                }
                if matches!(plan, crate::core::recording_controls::LinuxRecordingIndicator::OnScreen { stroke: true, .. }) {
                    let strokes = crate::core::recording_controls::outside_capture_strokes(
                        configuration.screen_frame, region, 2.0,
                    );
                    if let Err(error) = platform::linux_recording_indicator::show_recording_outline(region, &strokes) {
                        log::warn!("recording outline unavailable: {error}");
                    }
                }
                platform::linux_recording_indicator::arm_recording_feedback(plan);
            }
            if configuration.options.highlights_clicks {
                create_ripple_window(&app, &configuration)?;
            }
            if configuration.options.shows_keystrokes {
                create_keys_window(&app, &configuration)?;
            }
            #[cfg(not(target_os = "linux"))]
            crate::recording_annotations::prepare(&app, &configuration, session_id);
            Ok(())
        }
    };
    #[cfg(target_os = "linux")]
    if let Err(error) = linux_run_on_main(&app, present_controls) {
        if show_recording_startup_failure(&app, startup_token, "Could not start screen recording.".into(), None) {
            return Err(error);
        }
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    if let Err(error) = present_controls() {
        if show_recording_startup_failure(&app, startup_token, "Could not start screen recording.".into(), None) {
            return Err(error);
        }
        return Ok(());
    }
    {
        // Countdown owns Escape until it has been hidden. Restoring the source
        // during countdown creation can race its ready/focus command. Respect
        // any application the user deliberately switched to during countdown.
        let frontmost_pid = platform::frontmost_application().map(|(pid, _)| pid);
        let return_pid = {
            let state = app.state::<AppState>();
            let recording = state.recording.lock().unwrap();
            if recording.session_id == session_id && recording.startup_is_current(startup_token) {
                recording.recording_origin_to_restore(frontmost_pid)
            } else {
                None
            }
        };
        if let Some(pid) = return_pid {
            platform::activate_application(pid);
        }
    }
    if configuration.options.highlights_clicks {
        // The click monitor needs the Input Monitoring permission; install
        // it only while highlighting clicks (avoids a permission prompt at
        // every launch).
        if let Err(error) = crate::ensure_click_monitor(&app) {
            log::error!("recording: global click monitor unavailable: {error}");
            let message = "Input Monitoring is off. Enable please-guide-me in System Settings to highlight clicks while recording.";
            #[cfg(target_os = "macos")]
            let recovery = Some(RecoveryAction::OpenInputMonitoringSettings);
            #[cfg(any(windows, target_os = "linux"))]
            let recovery = None;
            if show_recording_startup_failure(&app, startup_token, message.into(), recovery) {
                return Err(error.to_string());
            }
            return Ok(());
        }
    }
    if configuration.options.shows_keystrokes {
        // The key monitor needs the Input Monitoring permission; install it
        // only while showing keystrokes (avoids a permission prompt at every
        // launch).
        if let Err(error) = crate::ensure_key_monitor(&app) {
            log::error!("recording: global key monitor unavailable: {error}");
            #[cfg(target_os = "macos")]
            let (message, recovery) = (
                "Input Monitoring is off. Enable please-guide-me in System Settings to show keystrokes while recording.",
                Some(RecoveryAction::OpenInputMonitoringSettings),
            );
            #[cfg(not(target_os = "macos"))]
            let (message, recovery) = (
                "Keystrokes could not be shown while recording.",
                None,
            );
            if show_recording_startup_failure(&app, startup_token, message.into(), recovery) {
                return Err(error.to_string());
            }
            return Ok(());
        }
    }

    // Windows MP4 and GIF sessions both start with the native Media Foundation
    // MP4 fallback, so encoder preparation is immediate and offline. Other
    // platform-native encoder setup finishes before capture begins.
    let prepared = match prepare_encoder(app.clone(), configuration.options.output_format).await {
        Ok(prepared) => prepared,
        Err(error) => {
            log::error!("recording: encoder preparation failed: {error}");
            if show_recording_startup_failure(&app, startup_token, "Could not start the video encoder.".into(), None) {
                return Err(error);
            }
            return Ok(());
        }
    };

    if !startup_is_current(&app, startup_token) {
        return Ok(());
    }

    let out_path = std::env::temp_dir().join(format!(
        "kiri-recording-{}.mp4",
        uuid::Uuid::new_v4().to_string().to_lowercase()
    ));

    let (senders, receivers) = recording_channels(configuration.options.clone());
    let mut started = match start_recorder(&app, &configuration, session_id, senders) {
        Ok(started) => started,
        Err(error) => {
            log::error!("recording: start_recorder failed: {error}");
            if show_recording_startup_failure(&app, startup_token, recording_start_error_notice(&error, false), None) {
                return Err(error);
            }
            return Ok(());
        }
    };
    if !startup_is_current(&app, startup_token) {
        let _ = started.recorder.stop();
        let _ = std::fs::remove_file(out_path);
        return Ok(());
    }
    let encoder = match start_encoder(
        &prepared,
        &configuration,
        out_path.clone(),
        receivers,
        &started,
    ) {
        Ok(encoder) => encoder,
        Err(error) => {
            log::error!("recording: start_encoder failed: {error}");
            let _ = started.recorder.stop();
            let _ = std::fs::remove_file(&out_path);
            if show_recording_startup_failure(&app, startup_token, recording_encoder_error_notice(&error), None) {
                return Err(error);
            }
            return Ok(());
        }
    };

    let stale_active = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        let active = ActiveRecording {
            encoder: Some(encoder),
            recorder: Some(started.recorder),
        };
        match recording.complete_startup(startup_token, active) {
            Ok(()) => {
                emit_recording_state(&app, &recording);
                None
            }
            Err(active) => Some(active),
        }
    };
    if let Some(active) = stale_active {
        discard_active_recording(active);
        let _ = std::fs::remove_file(out_path);
        return Ok(());
    }

    // A single session-owned clock survives pause/resume and refreshes the
    // control panel without counting paused time.
    spawn_recording_clock(&app, session_id);

    emit_notice(
        &app,
        "Recording Started".into(),
        "record.circle.fill".into(),
    );
    #[cfg(target_os = "linux")]
    platform::linux_recording_indicator::refresh_armed_notice(&interface_language(&app), false);
    Ok(())
}
