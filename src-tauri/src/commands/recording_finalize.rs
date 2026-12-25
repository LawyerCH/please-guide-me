//! Recording finalization, recovery import, and cleanup.
use super::*;

pub(crate) struct RecordingFinalizeOutcome {
    pub(crate) asset: CaptureAsset,
    pub(crate) gif_fallback: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct RecordingFinalizeMetadata {
    pub(crate) gif_quality: GifQuality,
    pub(crate) pixel_width: i64,
    pub(crate) pixel_height: i64,
    pub(crate) duration: Option<f64>,
}

pub(crate) enum RecordingFinalizeError {
    Queued(String),
    Failed(String),
}

impl RecordingFinalizeError {
    pub(crate) fn is_queued(&self) -> bool {
        matches!(self, Self::Queued(_))
    }
}

impl std::fmt::Display for RecordingFinalizeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Queued(message) | Self::Failed(message) => formatter.write_str(message),
        }
    }
}

pub(crate) fn import_recording_file(
    state: &AppState,
    path: &std::path::Path,
    kind: CaptureKind,
    extension: &str,
    pixel_width: i64,
    pixel_height: i64,
    duration: Option<f64>,
) -> Result<CaptureAsset, String> {
    let mut context = state.library.lock().unwrap();
    context
        .library_mut()
        .map_err(|error| error.to_string())?
        .import_file(
            path,
            kind,
            extension,
            pixel_width,
            pixel_height,
            duration,
            None,
        )
        .map_err(|error| error.to_string())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn import_recovery_output(
    state: &AppState,
    path: &std::path::Path,
    pending: &PendingRecording,
    kind: CaptureKind,
    extension: &str,
    pixel_width: i64,
    pixel_height: i64,
    duration: Option<f64>,
) -> Result<CaptureAsset, String> {
    let mut context = state.library.lock().unwrap();
    context
        .library_mut()
        .map_err(|error| error.to_string())?
        .import_file_with_stable_id(
            path,
            pending.id,
            pending.created_at,
            kind,
            extension,
            pixel_width,
            pixel_height,
            duration,
            None,
        )
        .map_err(|error| error.to_string())
}

pub(crate) fn finalize_recording(
    app: &AppHandle,
    segments: Vec<PathBuf>,
    output_format: RecordingOutputFormat,
    windows_native: bool,
    metadata: Option<RecordingFinalizeMetadata>,
) -> Result<RecordingFinalizeOutcome, RecordingFinalizeError> {
    let state = app.state::<AppState>();
    let _recovery_transition = state.recording_recovery_transition.lock().unwrap();
    let merged_path = std::env::temp_dir().join(format!(
        "kiri-recording-merged-{}.mp4",
        uuid::Uuid::new_v4().to_string().to_lowercase()
    ));
    let mut merge_completed = false;
    let mut pending = None;
    let result: Result<RecordingFinalizeOutcome, String> = (|| {
        if windows_native {
            if segments.len() != 1 {
                return Err("The Windows recording did not produce exactly one segment.".into());
            }
            std::fs::copy(&segments[0], &merged_path)
                .map_err(|error| format!("could not stage the Windows MP4: {error}"))?;
        } else {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            crate::record::merge_segments_native(&segments, &merged_path)
                .map_err(|e| e.to_string())?;
            #[cfg(windows)]
            return Err("The Windows recording unexpectedly used segmented output.".into());
        }
        merge_completed = true;
        let (pixel_width, pixel_height, duration) = if windows_native {
            metadata
                .map(|metadata| {
                    (
                        metadata.pixel_width,
                        metadata.pixel_height,
                        metadata.duration,
                    )
                })
                .unwrap_or((0, 0, None))
        } else {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                crate::record::probe_video_native(&merged_path).unwrap_or((0, 0, None))
            }
            #[cfg(windows)]
            {
                (0, 0, None)
            }
        };
        match state.recording_recovery.lock().unwrap().persist(
            &merged_path,
            pixel_width,
            pixel_height,
            duration,
        ) {
            Ok(recording) => pending = Some(recording),
            Err(error) => {
                log::error!("recording: could not stage finalized MP4 for recovery: {error}")
            }
        }

        if output_format == RecordingOutputFormat::Mp4 {
            if let Some(pending) = pending.as_mut() {
                state
                    .recording_recovery
                    .lock()
                    .unwrap()
                    .prepare_import(pending, CaptureKind::Video, &merged_path)
                    .map_err(|error| error.to_string())?;
            }
            let asset = import_finalized_output(
                &state,
                &merged_path,
                pending.as_ref(),
                CaptureKind::Video,
                "mp4",
                pixel_width,
                pixel_height,
                duration,
            )?;
            return Ok(RecordingFinalizeOutcome {
                asset,
                gif_fallback: false,
            });
        }

        let gif_result = (|| {
            let (gif_path, gif_width, gif_height, gif_duration) =
                export_gif_file(
                    metadata.map(|meta| meta.gif_quality).unwrap_or_default(),
                    &merged_path, pixel_width, pixel_height, duration,
                    &crate::gif::GifControl::default(), &mut |_, _| {},
                )?;
            with_owned_gif_output(gif_path, |gif_path| {
                if let Some(pending) = pending.as_mut() {
                    state
                        .recording_recovery
                        .lock()
                        .unwrap()
                        .prepare_import(pending, CaptureKind::Gif, gif_path)
                        .map_err(|error| error.to_string())?;
                }
                import_finalized_output(
                    &state,
                    gif_path,
                    pending.as_ref(),
                    CaptureKind::Gif,
                    "gif",
                    gif_width,
                    gif_height,
                    gif_duration.or(duration),
                )
            })
        })();

        match gif_result {
            Ok(asset) => Ok(RecordingFinalizeOutcome {
                asset,
                gif_fallback: false,
            }),
            Err(gif_error) => {
                log::warn!(
                    "recording: GIF finalization failed, preserving the MP4 fallback: {gif_error}"
                );
                if let Some(pending) = pending.as_mut() {
                    state
                        .recording_recovery
                        .lock()
                        .unwrap()
                        .prepare_import(pending, CaptureKind::Video, &merged_path)
                        .map_err(|error| error.to_string())?;
                }
                let asset = import_finalized_output(
                    &state,
                    &merged_path,
                    pending.as_ref(),
                    CaptureKind::Video,
                    "mp4",
                    pixel_width,
                    pixel_height,
                    duration,
                )
                .map_err(|fallback_error| {
                    format!(
                        "GIF finalization failed: {gif_error}; MP4 fallback failed: {fallback_error}"
                    )
                })?;
                Ok(RecordingFinalizeOutcome {
                    asset,
                    gif_fallback: true,
                })
            }
        }
    })();
    let recovery_kept = pending.as_ref().is_some_and(|pending| {
        state
            .recording_recovery
            .lock()
            .unwrap()
            .validate_video(pending)
            .is_ok()
    });
    let durably_kept = result.is_ok() || recovery_kept;
    if result.is_ok() {
        if let Some(mut pending) = pending.take() {
            if let Err(error) = cleanup_verified_recovery(&state, &mut pending) {
                log::warn!(
                    "recording: imported recovery {} could not be cleaned: {error}",
                    pending.id
                );
            }
        }
    }
    cleanup_finalization_files(&segments, &merged_path, merge_completed, durably_kept);

    match result {
        Ok(outcome) => {
            emit_library_changed(app);
            Ok(outcome)
        }
        Err(error) if recovery_kept => {
            emit_library_changed(app);
            Err(RecordingFinalizeError::Queued(error))
        }
        Err(error) => Err(RecordingFinalizeError::Failed(error)),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn import_finalized_output(
    state: &AppState,
    path: &std::path::Path,
    pending: Option<&PendingRecording>,
    kind: CaptureKind,
    extension: &str,
    pixel_width: i64,
    pixel_height: i64,
    duration: Option<f64>,
) -> Result<CaptureAsset, String> {
    match pending {
        Some(pending) => import_recovery_output(
            state,
            path,
            pending,
            kind,
            extension,
            pixel_width,
            pixel_height,
            duration,
        ),
        None => import_recording_file(
            state,
            path,
            kind,
            extension,
            pixel_width,
            pixel_height,
            duration,
        ),
    }
}

pub(crate) fn cleanup_finalization_files(
    segments: &[PathBuf],
    merged_path: &std::path::Path,
    merge_completed: bool,
    durably_kept: bool,
) {
    if durably_kept {
        for segment in segments {
            let _ = std::fs::remove_file(segment);
        }
        let _ = std::fs::remove_file(merged_path);
    } else if !merge_completed {
        let _ = std::fs::remove_file(merged_path);
    }
}
