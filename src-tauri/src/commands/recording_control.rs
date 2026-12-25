//! Recording pause, resume, stop, and shortcut commands.
use super::*;

#[tauri::command]
pub async fn pause_recording(app: AppHandle) -> Result<(), String> {
    pause_recording_session(app, None).await
}

pub(crate) async fn pause_recording_session(app: AppHandle, expected_session: Option<uuid::Uuid>) -> Result<(), String> {
    log::info!("pause_recording: called");
    let (active, session_id) = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if !recording.accepts_recording_action(expected_session)
            || !recording.is_recording || recording.is_transitioning {
            return Ok(());
        }
        recording.elapsed_before_segment = crate::state::recording_state(&recording).elapsed;
        recording.started_at = None;
        recording.is_recording = false;
        recording.is_transitioning = true;
        emit_recording_state(&app, &recording);
        (recording.active.take(), recording.session_id)
    };
    crate::recording_annotations::pause(&app, session_id);
    let Some(mut active) = active else {
        let error = "The active recording session is unavailable.".to_string();
        reset_recording_session(&app);
        return Err(error);
    };

    if active
        .encoder
        .as_ref()
        .is_some_and(crate::record::SegmentEncoder::is_windows_native)
    {
        let pause_result = active
            .recorder
            .as_mut()
            .ok_or_else(|| "The native recorder is unavailable.".to_string())
            .and_then(|recorder| recorder.pause().map_err(|error| error.to_string()));
        if let Err(error) = pause_result {
            discard_active_recording(active);
            reset_recording_session(&app);
            return Err(error);
        }
        if let Some(encoder) = active.encoder.as_ref() {
            encoder.set_windows_paused(true);
        }
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        recording.active = Some(active);
        recording.is_paused = true;
        recording.is_transitioning = false;
        emit_recording_state(&app, &recording);
        emit_notice(&app, "Recording Paused".into(), "pause.circle.fill".into());
        #[cfg(target_os = "linux")]
        platform::linux_recording_indicator::refresh_armed_notice(&interface_language(&app), true);
        return Ok(());
    }

    let mut segment_path = None;
    let mut failure = None;
    match active.recorder.take() {
        Some(mut recorder) => {
            if let Err(error) = recorder.stop() {
                failure = Some(error.to_string());
            }
        }
        None => failure = Some("The native recorder is unavailable.".into()),
    }
    if failure.is_none() {
        match active.encoder.take() {
            Some(encoder) => match encoder.finish() {
                Ok(path) => segment_path = Some(path),
                Err(error) => failure = Some(error.to_string()),
            },
            None => failure = Some("The video encoder is unavailable.".into()),
        }
    } else if let Some(encoder) = active.encoder.take() {
        encoder.cancel();
    }
    drop(active);

    if let Some(error) = failure {
        log::error!("recording: current segment failed while pausing: {error}");
        let completed_segments = take_completed_recording_segments(&app);
        reset_recording_session(&app);
        let (message, recovery_error) = match recover_completed_recording(&app, completed_segments) {
            Ok(true) => (
                "The current recording section failed. Earlier completed sections were saved as a partial recording."
                    .to_string(),
                None,
            ),
            Ok(false) => ("Could not pause screen recording.".to_string(), None),
            Err(recovery_error) => (
                "Could not pause screen recording. please-guide-me kept the completed sections so they are not lost."
                    .to_string(),
                Some(recovery_error),
            ),
        };
        emit_error(&app, message, None);
        return Err(match recovery_error {
            Some(recovery_error) => {
                format!("{error}; partial recording recovery failed: {recovery_error}")
            }
            None => error,
        });
    }
    let state = app.state::<AppState>();
    let mut recording = state.recording.lock().unwrap();
    if let Some(path) = segment_path {
        recording.segments.push(path);
    }
    recording.is_paused = true;
    recording.is_transitioning = false;
    emit_recording_state(&app, &recording);
    emit_notice(&app, "Recording Paused".into(), "pause.circle.fill".into());
    #[cfg(target_os = "linux")]
    platform::linux_recording_indicator::refresh_armed_notice(&interface_language(&app), true);
    Ok(())
}

#[tauri::command]
pub async fn resume_recording(app: AppHandle) -> Result<(), String> {
    resume_recording_session(app, None).await
}

pub(crate) async fn resume_recording_session(app: AppHandle, expected_session: Option<uuid::Uuid>) -> Result<(), String> {
    log::info!("resume_recording: called");
    let resumed_native = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if !recording.accepts_recording_action(expected_session) { return Ok(()); }
        let is_native = recording
            .active
            .as_ref()
            .and_then(|active| active.encoder.as_ref())
            .is_some_and(crate::record::SegmentEncoder::is_windows_native);
        if !recording.is_paused || recording.is_transitioning || !is_native {
            false
        } else {
            let active = recording
                .active
                .as_mut()
                .ok_or_else(|| "The active recording session is unavailable.".to_string())?;
            let recorder = active
                .recorder
                .as_mut()
                .ok_or_else(|| "The native recorder is unavailable.".to_string())?;
            recorder.resume().map_err(|error| error.to_string())?;
            if let Some(encoder) = active.encoder.as_ref() {
                encoder.set_windows_paused(false);
            }
            recording.is_paused = false;
            recording.is_recording = true;
            recording.started_at = Some(std::time::Instant::now());
            emit_recording_state(&app, &recording);
            true
        }
    };
    if resumed_native {
        emit_notice(&app, "Recording Resumed".into(), "play.circle.fill".into());
        #[cfg(target_os = "linux")]
        platform::linux_recording_indicator::refresh_armed_notice(&interface_language(&app), false);
        return Ok(());
    }

    let (configuration, session_id) = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if !recording.accepts_recording_action(expected_session)
            || !recording.is_paused || recording.is_transitioning {
            return Ok(());
        }
        let Some(configuration) = recording.configuration.clone() else {
            return Err("No recording configuration.".into());
        };
        recording.is_transitioning = true;
        emit_recording_state(&app, &recording);
        (configuration, recording.session_id)
    };

    // Resolve the encoder before recreating bounded capture channels. A
    // normal resume hits AppState's initialized path immediately; the async
    // boundary also makes inconsistent/direct IPC fail safely.
    let prepared = match prepare_encoder(app.clone(), configuration.options.output_format).await {
        Ok(prepared) => prepared,
        Err(error) => {
            log::error!("recording: resume encoder preparation failed: {error}");
            emit_error(&app, "Could not prepare the video encoder.".into(), None);
            recover_failed_resume(&app);
            return Err(error);
        }
    };

    let out_path = std::env::temp_dir().join(format!(
        "kiri-recording-{}.mp4",
        uuid::Uuid::new_v4().to_string().to_lowercase()
    ));

    let (senders, receivers) = recording_channels(configuration.options.clone());
    let mut started = match start_recorder(&app, &configuration, session_id, senders) {
        Ok(started) => started,
        Err(error) => {
            log::error!("recording: start_recorder failed: {error}");
            emit_error(&app, recording_start_error_notice(&error, true), None);
            recover_failed_resume(&app);
            return Err(error);
        }
    };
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
            let _ = std::fs::remove_file(out_path);
            emit_error(&app, recording_encoder_error_notice(&error), None);
            recover_failed_resume(&app);
            return Err(error);
        }
    };

    {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        recording.is_paused = false;
        recording.is_transitioning = false;
        recording.is_recording = true;
        recording.started_at = Some(std::time::Instant::now());
        recording.active = Some(ActiveRecording {
            encoder: Some(encoder),
            recorder: Some(started.recorder),
        });
        emit_recording_state(&app, &recording);
    }
    emit_notice(&app, "Recording Resumed".into(), "play.circle.fill".into());
    #[cfg(target_os = "linux")]
    platform::linux_recording_indicator::refresh_armed_notice(&interface_language(&app), false);
    Ok(())
}

#[tauri::command]
pub async fn stop_recording(app: AppHandle) -> Result<(), String> {
    stop_recording_session(app, None, None)
}

pub(crate) async fn perform_recording_shortcut(
    app: AppHandle, session_id: uuid::Uuid, action: ShortcutAction, paused: bool,
) -> Result<(), String> {
    match action {
        ShortcutAction::RecordingStop => stop_recording_session(app, None, Some(session_id)),
        ShortcutAction::RecordingDraw | ShortcutAction::RecordingClear if !paused =>
            crate::recording_annotations::shortcut(&app, session_id, action == ShortcutAction::RecordingClear),
        ShortcutAction::RecordingPauseResume if paused => resume_recording_session(app, Some(session_id)).await,
        ShortcutAction::RecordingPauseResume => pause_recording_session(app, Some(session_id)).await,
        _ => Ok(()),
    }
}

pub(crate) fn stop_failed_recording(app: &AppHandle, session_id: uuid::Uuid) -> Result<(), String> {
    stop_recording_session(app.clone(), Some(session_id), Some(session_id))
}

pub(crate) fn stop_recording_session(
    app: AppHandle,
    failed_session: Option<uuid::Uuid>,
    expected_session: Option<uuid::Uuid>,
) -> Result<(), String> {
    if failed_session.is_none() {
        log::info!("stop_recording: called");
    }
    let abandoned_startup = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if !recording.accepts_recording_action(expected_session) { return Ok(()); }
        if failed_session.is_none()
            && recording.is_starting
            && !recording.is_recording
            && !recording.is_paused
        {
            let abandoned = recording.take_and_reset();
            emit_recording_state(&app, &recording);
            Some(abandoned)
        } else {
            None
        }
    };
    if let Some(abandoned) = abandoned_startup {
        cleanup_abandoned_recording(&app, abandoned);
        return Ok(());
    }

    let (
        segments,
        mut active,
        ink,
        needs_active_segment,
        return_pid,
        was_kiri_frontmost,
        output_format,
        completion_monitor,
        windows_native,
        finalize_metadata,
    ) = {
        let state = app.state::<AppState>();
        let mut recording = state.recording.lock().unwrap();
        if !recording.accepts_recording_action(expected_session) { return Ok(()); }
        if failed_session.is_some_and(|id| !recording.capture_failed(id)) {
            return Ok(());
        }
        if !(recording.is_recording || recording.is_paused) || recording.is_transitioning {
            return Ok(());
        }
        let needs_active_segment = recording.is_recording;
        let elapsed = crate::state::recording_state(&recording).elapsed;
        let windows_native = recording
            .active
            .as_ref()
            .and_then(|active| active.encoder.as_ref())
            .is_some_and(crate::record::SegmentEncoder::is_windows_native);
        let finalize_metadata =
            recording
                .configuration
                .as_ref()
                .map(|configuration| RecordingFinalizeMetadata {
                    gif_quality: configuration.gif_quality,
                    pixel_width: crate::core::policy::RecordingPolicy::pixel_dimension(
                        configuration.region.width,
                        configuration.backing_scale,
                    ),
                    pixel_height: crate::core::policy::RecordingPolicy::pixel_dimension(
                        configuration.region.height,
                        configuration.backing_scale,
                    ),
                    duration: (elapsed > 0.0).then_some(elapsed),
                });
        if let Some(encoder) = recording.active.as_ref().and_then(|active| active.encoder.as_ref()) {
            encoder.set_windows_paused(true);
        }
        recording.is_recording = false;
        recording.is_paused = false;
        recording.is_finalizing = true;
        recording.started_at = None;
        emit_recording_state(&app, &recording);
        (
            recording.take_completed_segments(),
            recording.active.take(),
            std::mem::take(&mut recording.ink),
            needs_active_segment,
            recording.return_pid,
            recording.was_kiri_frontmost,
            recording
                .configuration
                .as_ref()
                .map(|configuration| configuration.options.output_format)
                .unwrap_or_default(),
            recording.completion_monitor.take(),
            windows_native,
            finalize_metadata,
        )
    };

    crate::recording_annotations::release(&ink);
    stop_click_monitor(&app);
    stop_key_monitor(&app);
    close_recording_windows(&app);

    let completion_id = uuid::Uuid::new_v4().to_string();
    let save_job = RecordingSaveJobGuard::begin(&app, RecordingSaveJobDto {
        id: completion_id.clone(),
        kind: match output_format {
            RecordingOutputFormat::Mp4 => "video",
            RecordingOutputFormat::Gif => "gif",
        }.into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        duration: finalize_metadata.and_then(|metadata| metadata.duration),
        pixel_width: finalize_metadata.map_or(0, |metadata| metadata.pixel_width),
        pixel_height: finalize_metadata.map_or(0, |metadata| metadata.pixel_height),
    });

    // Entire stop + finalize runs on a background thread: recorder.stop()
    // and encoder.finish() can block on SCK/native callbacks, and merging
    // + probing takes time. The UI already shows the finalizing spinner, so
    // the async command returns immediately and the panel stays responsive.
    let handle = app.clone();
    std::thread::spawn(move || {
        let _save_job = save_job;
        let mut failure = None;
        let mut final_segments = segments;
        if let Some(active) = active.as_mut() {
            #[cfg(target_os = "linux")]
            {
                failure = active.encoder.as_ref().and_then(|encoder| encoder.unexpected_failure());
            }
            match active.recorder.take() {
                Some(mut recorder) => {
                    if let Err(error) = recorder.stop() {
                        failure.get_or_insert_with(|| error.to_string());
                    }
                }
                None if needs_active_segment => {
                    failure = Some("The native recorder is unavailable.".into())
                }
                None => {}
            }
        }
        // The source no longer samples the desktop. Remove visible marks
        // immediately even when the encoder needs time to drain or cancel.
        crate::recording_annotations::close_session(ink);
        if let Some(mut active) = active {
            if failure.is_none() {
                match active.encoder.take() {
                    Some(encoder) => match encoder.finish() {
                        Ok(path) => final_segments.push(path),
                        Err(error) => failure = Some(error.to_string()),
                    },
                    None if needs_active_segment => {
                        failure = Some("The video encoder is unavailable.".into())
                    }
                    None => {}
                }
            } else if let Some(encoder) = active.encoder.take() {
                encoder.cancel();
            }
        } else if needs_active_segment {
            failure = Some("The active recording session is unavailable.".into());
        }

        // The native capture session is over once its final MP4 segment has
        // been closed. Release the global recording lock and restore the
        // source application before potentially long merge/GIF work so an
        // unlimited-duration GIF never blocks the next capture or holds
        // focus for the whole conversion.
        reset_recording_session(&handle);
        if !was_kiri_frontmost {
            if let Some(pid) = return_pid {
                platform::activate_application(pid);
            }
        }

        if let Some(error) = failure {
            log::error!("recording: active segment failed while stopping: {error}");
            let recovery = recover_completed_recording(&handle, final_segments);
            let message = match recovery {
                Ok(true) => "Screen recording stopped unexpectedly. Earlier completed sections were saved as a partial recording."
                    .to_string(),
                Ok(false) => {
                    #[cfg(target_os = "linux")]
                    {
                        [
                            crate::linux_audio::AUDIO_UNAVAILABLE,
                            crate::linux_audio::MICROPHONE_UNAVAILABLE,
                            crate::linux_audio::AUDIO_RECORDING_FAILED,
                        ]
                        .into_iter().find(|message| error.contains(message))
                        .unwrap_or("Could not save the recording.").to_string()
                    }
                    #[cfg(not(target_os = "linux"))]
                    { "Could not save the recording.".to_string() }
                },
                Err(recovery_error) => {
                    log::error!("recording: partial recording recovery failed: {recovery_error}");
                    "Could not save the recording. please-guide-me kept the completed sections so they are not lost."
                        .to_string()
                }
            };
            #[cfg(target_os = "linux")]
            emit_notice_on_monitor(
                &handle,
                message.clone(),
                "exclamationmark.triangle.fill".into(),
                completion_monitor,
            );
            emit_error(&handle, message, None);
        } else {
            let (processing_kind, processing_title, processing_detail) = match output_format {
                RecordingOutputFormat::Mp4 => ("video", "Saving Recording", "MP4"),
                RecordingOutputFormat::Gif => (
                    "gif", "Creating GIF",
                    finalize_metadata.map(|meta| meta.gif_quality).unwrap_or_default().processing_detail(),
                ),
            };
            show_completion_preview(
                &handle,
                &CompletionPreviewDto::processing(
                    completion_id.clone(),
                    processing_kind,
                    processing_title,
                    processing_detail,
                ),
                completion_monitor.clone(),
            );
            let result = finalize_recording(
                &handle,
                final_segments,
                output_format,
                windows_native,
                finalize_metadata,
            );
            match result {
                Ok(outcome) => show_completion_preview(
                    &handle,
                    &CompletionPreviewDto::ready(
                        completion_id,
                        &outcome.asset,
                        if outcome.gif_fallback {
                            "GIF Failed — Recording Saved as MP4"
                        } else if outcome.asset.kind == CaptureKind::Gif {
                            "GIF Created"
                        } else {
                            "Recording Saved"
                        },
                        completion_asset_detail(&outcome.asset),
                        false,
                    ),
                    completion_monitor,
                ),
                Err(error) if error.is_queued() => {
                    log::warn!("recording: final import queued for retry: {error}");
                    emit_notice_on_monitor(
                        &handle,
                        "A recording is waiting to save".into(),
                        "arrow.clockwise".into(),
                        completion_monitor,
                    );
                }
                Err(error) => {
                    log::error!("recording: final import failed: {error}");
                    emit_notice_on_monitor(
                        &handle,
                        "Could not save the recording".into(),
                        "exclamationmark.triangle.fill".into(),
                        completion_monitor,
                    );
                    emit_error(&handle, "Could not save the recording.".into(), None);
                }
            }
        }
    });
    Ok(())
}
