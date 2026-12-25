//! Clipboard, media import, video export and GIF commands.

use super::*;


// One owner-bound native export at a time bounds encoder and temporary disk
// pressure. Keep the entry until native cancellation has actually finished.
pub(crate) struct ActiveVideoExport {
    request_id: uuid::Uuid,
    owner: String,
    control: crate::video_export::ExportControl,
}
pub(crate) static VIDEO_EXPORT_JOB: std::sync::Mutex<Option<ActiveVideoExport>> = std::sync::Mutex::new(None);
pub(crate) struct VideoExportPermit(uuid::Uuid);
impl Drop for VideoExportPermit {
    fn drop(&mut self) {
        let mut job = VIDEO_EXPORT_JOB
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if job.as_ref().is_some_and(|job| job.request_id == self.0) {
            *job = None;
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoExportProgressDto {
    request_id: String,
    #[serde(flatten)]
    update: crate::video_export::ExportProgress,
}

#[tauri::command]
pub fn cancel_video_export(window: WebviewWindow, request_id: String) -> Result<bool, String> {
    let request_id = uuid::Uuid::parse_str(&request_id).map_err(|error| error.to_string())?;
    let job = VIDEO_EXPORT_JOB
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    Ok(job
        .as_ref()
        .filter(|job| job.request_id == request_id && job.owner == window.label())
        .is_some_and(|job| job.control.request_cancel()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaImportResult {
    ids: Vec<String>,
    failed: usize,
}

#[tauri::command]
pub async fn import_media(
    app: AppHandle,
    window: WebviewWindow,
    paths: Option<Vec<String>>,
) -> Result<MediaImportResult, String> {
    use tauri_plugin_dialog::DialogExt;
    require_library_window(&window)?;
    let selected: Vec<PathBuf> = if let Some(paths) = paths {
        paths.into_iter().map(PathBuf::from).collect()
    } else {
        let dialog_app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            dialog_app
                .dialog()
                .file()
                .add_filter(
                    "Images and videos",
                    &["png", "jpg", "jpeg", "webp", "mp4", "mov"],
                )
                .blocking_pick_files()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|path| path.into_path().ok())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| e.to_string())?
    };
    if selected.len() > 32 {
        return Err("Import at most 32 files at a time".into());
    }
    let state = app.state::<AppState>();
    let (identity, generation) = {
        let context = state.library.lock().unwrap();
        (
            context.expected_library_id(),
            context.expected_library_generation(),
        )
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut result = MediaImportResult {
            ids: vec![],
            failed: 0,
        };
        for path in selected {
            let imported = (|| -> Result<String, String> {
                let prepared = crate::media_import::prepare(&path).map_err(|e| e.to_string())?;
                let state = app.state::<AppState>();
                let mut context = state.library.lock().unwrap();
                if context.expected_library_id() != identity
                    || context.expected_library_generation() != generation
                {
                    return Err("Library changed during import".into());
                }
                let asset = context
                    .library_mut()
                    .map_err(|e| e.to_string())?
                    .import_file_with_title(
                        &prepared.file,
                        prepared.kind,
                        prepared.extension,
                        prepared.width,
                        prepared.height,
                        prepared.duration,
                        None,
                        crate::media_import::display_title(&path),
                    )
                    .map_err(|e| e.to_string())?;
                Ok(asset.id.to_string())
            })();
            match imported {
                Ok(id) => result.ids.push(id),
                Err(_) => result.failed += 1,
            }
        }
        if !result.ids.is_empty() {
            emit_library_changed(&app);
        }
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn paste_clipboard_image(window: WebviewWindow, app: AppHandle) -> Result<AssetDto, String> {
    require_library_window(&window)?;
    let state = app.state::<AppState>();
    let (identity, generation) = {
        let context = state.library.lock().unwrap();
        (context.expected_library_id(), context.expected_library_generation())
    };
    tauri::async_runtime::spawn_blocking(move || {
        let png = platform::read_image_from_clipboard().map_err(|error| error.to_string())?;
        let prepared = crate::media_import::prepare_clipboard_png(&png).map_err(|error| error.to_string())?;
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        if context.expected_library_id() != identity || context.expected_library_generation() != generation {
            return Err("Library changed during import.".to_string());
        }
        let asset = context.library_mut().map_err(|error| error.to_string())?
            .import_file_with_title(&prepared.file, CaptureKind::Image, "png", prepared.width,
                prepared.height, None, None, None).map_err(|error| error.to_string())?;
        drop(context);
        emit_library_changed(&app);
        Ok(asset_dto(&asset))
    }).await.map_err(|_| "Clipboard image import stopped unexpectedly.".to_string())?
}

#[tauri::command]
pub async fn export_video_copy(
    window: WebviewWindow,
    id: String,
    segments: Vec<crate::video_export::VideoSegment>,
    effects: Vec<crate::video_export::VideoEffect>,
    annotations: Vec<crate::video_export::VideoAnnotation>,
    preset: crate::video_export::VideoExportPreset,
    request_id: Option<String>,
) -> Result<String, String> {
    use crate::video_export_failure::{report, ExportStage};
    let app = window.app_handle().clone();
    let parsed = uuid::Uuid::parse_str(&id)
        .map_err(|error| report(ExportStage::Request, error.into()))?;
    if window.label() != format!("viewer-{parsed}") {
        return Err(report(ExportStage::Request, anyhow::anyhow!("Invalid export owner")));
    }
    if segments.is_empty() || segments.len() > 128 || effects.len() > 128 || annotations.len() > 128
    {
        return Err(report(ExportStage::Request, anyhow::anyhow!("Invalid video edit size")));
    }
    let request_id = request_id
        .as_deref()
        .map(uuid::Uuid::parse_str)
        .transpose()
        .map_err(|error| report(ExportStage::Request, error.into()))?
        .unwrap_or_else(uuid::Uuid::new_v4);
    let progress_window = window.clone();
    let control = crate::video_export::ExportControl::new(move |update| {
        let _ = progress_window.emit(
            "video-export-progress",
            VideoExportProgressDto {
                request_id: request_id.to_string(),
                update,
            },
        );
    });
    let permit = {
        let mut job = VIDEO_EXPORT_JOB
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if job.is_some() {
            return Err(report(ExportStage::Request, anyhow::anyhow!("Export already active")));
        }
        *job = Some(ActiveVideoExport {
            request_id,
            owner: window.label().to_owned(),
            control: control.clone(),
        });
        VideoExportPermit(request_id)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        let mut stage = ExportStage::Source;
        let result = (|| -> anyhow::Result<String> {
            control.check()?;
            control.report(crate::video_export::ExportPhase::Preparing, None);
            let state = app.state::<AppState>();
            // Open under the library lock, then copy from the stable file handle
            // outside it. A large video on an external disk must not block UI commands.
            let (asset, mut source, library_id, generation) = {
                let mut context = state.library.lock().unwrap();
                let library_id = context.expected_library_id();
                let generation = context.expected_library_generation();
                let library = context.library()?;
                let asset = library
                    .asset_by_id(&parsed)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("The capture could not be found"))?;
                if asset.kind != CaptureKind::Video || asset.trashed_at.is_some() {
                    anyhow::bail!("Only active video captures can be exported");
                }
                let source = library.readable_asset_url(&asset)?;
                let source = std::fs::File::open(source)?;
                (asset, source, library_id, generation)
            };
            let source_length = source.metadata()?.len();
            stage = ExportStage::Snapshot;
            let snapshot = crate::video_export::prepare_export_source(
                &mut source,
                source_length,
                &control,
            )?;
            drop(source);
            stage = ExportStage::Render;
            let (path, width, height, duration) =
                crate::video_export::export_video_with_annotations_controlled(
                    &snapshot,
                    &segments,
                    &effects,
                    &annotations,
                    preset,
                    &control,
                )?;
            // RAII also removes the finished temporary export on import failure.
            let output = tempfile::TempPath::try_from_path(path)?;
            stage = ExportStage::Save;
            let exported = {
                let mut context = state.library.lock().unwrap();
                if context.expected_library_id() != library_id
                    || context.expected_library_generation() != generation
                {
                    anyhow::bail!("The library changed during export");
                }
                control.begin_commit()?;
                control.report(crate::video_export::ExportPhase::Saving, None);
                context
                    .library_mut()?
                    .import_file(
                        &output,
                        CaptureKind::Video,
                        "mp4",
                        width,
                        height,
                        Some(duration),
                        asset.source_application.clone(),
                    )?
            };
            emit_library_changed(&app);
            Ok(exported.id.to_string())
        })();
        // Native APIs may add context to their cancellation errors. Keep this
        // exact sentinel stable so cancel never appears as an export failure.
        if control.is_cancelled() {
            Err(crate::video_export::EXPORT_CANCELLED.to_owned())
        } else {
            result.map_err(|error| report(stage, error))
        }
    })
    .await
    .map_err(|error| report(ExportStage::Worker, error.into()))?
}

#[tauri::command]
pub fn cancel_gif_conversion(app: AppHandle, window: WebviewWindow, id: String) -> Result<bool, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    if window.label() != "library" && window.label() != "toast" && window.label() != format!("viewer-{parsed}") {
        return Err("GIF cancellation requires its library or preview.".into());
    }
    let state = app.state::<AppState>();
    let controls = state.gif_controls.lock().unwrap();
    let cancelled = controls.get(&parsed).is_some_and(|control| control.request_cancel());
    if cancelled {
        // Serialize with progress updates; an old encoding update cannot replace cancelling.
        let mut conversions = state.gif_conversions.lock().unwrap();
        if let Some(job) = conversions.get_mut(&parsed) {
            job.phase = "cancelling";
            let _ = app.emit("gif-conversion-state", job.clone());
        }
    }
    Ok(cancelled)
}

#[tauri::command]
pub fn convert_to_gif(app: AppHandle, window: WebviewWindow, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let (asset, source_path, library_id, generation) = {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library_id = context.expected_library_id();
        let generation = context.expected_library_generation();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .cloned()
            .ok_or_else(|| "The capture could not be found.".to_string())?;
        let source_path = library
            .readable_asset_url(&asset)
            .map_err(|error| error.to_string())?;
        if asset.kind != CaptureKind::Video
            || !crate::core::policy::RecordingPolicy::is_gif_eligible(asset.duration)
        {
            return Err("Only recordings with a known duration can be converted to GIF.".into());
        }
        if window.label() != "library" && window.label() != "toast" && window.label() != format!("viewer-{parsed}") {
            return Err("GIF conversion requires its library or preview.".into());
        }
        // Register while the source path is protected by the library lock.
        // rename_asset follows the same library -> conversion-map lock order.
        let mut converting = state.gif_conversions.lock().unwrap();
        if converting.get(&parsed).is_some_and(|job| job.is_converting) {
            return Err("Already converting.".into());
        }
        converting.insert(parsed, GifConversionStateDto {
            id: id.clone(), is_converting: true, phase: "preparing", progress: None, error: None,
        });
        (asset, source_path, library_id, generation)
    };
    let control = crate::gif::GifControl::default();
    let quality = crate::state::load_gif_quality(&app);
    let from_completion = window.label() == "toast";
    let completion_monitor = from_completion
        .then(|| window.current_monitor().ok().flatten())
        .flatten();
    let completion_id = uuid::Uuid::new_v4().to_string();
    app.state::<AppState>().gif_controls.lock().unwrap().insert(parsed, control.clone());
    publish_gif_state(&app, GifConversionStateDto {
        id: id.clone(), is_converting: true, phase: "preparing", progress: None, error: None,
    });
    if from_completion {
        let mut preview = CompletionPreviewDto::processing(
            completion_id.clone(), "gif", "Creating GIF", &completion_asset_detail(&asset));
        preview.asset_id = Some(id.clone());
        show_completion_preview(
            &app,
            &preview,
            completion_monitor.clone(),
        );
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let mut last_progress = ("preparing", std::time::Instant::now());
        let mut report = |phase: &'static str, progress: Option<f64>| {
            let controls = handle.state::<AppState>();
            let _controls = controls.gif_controls.lock().unwrap();
            if control.is_cancelled() { return; }
            if phase == last_progress.0 && progress != Some(1.0) &&
                last_progress.1.elapsed() < std::time::Duration::from_millis(200) { return; }
            last_progress = (phase, std::time::Instant::now());
            publish_gif_state(&handle, GifConversionStateDto {
                id: id.clone(), is_converting: true, phase, progress, error: None,
            });
        };
        let result = convert_asset_to_gif(&handle, &asset, &source_path, (library_id, generation), quality, &control, &mut report);
        handle.state::<AppState>().gif_controls.lock().unwrap().remove(&parsed);
        let cancelled = control.is_cancelled();
        publish_gif_state(&handle, GifConversionStateDto {
            id: id.clone(), is_converting: false,
            phase: if cancelled { "cancelled" } else if result.is_ok() { "complete" } else { "failed" },
            progress: None, error: if cancelled { None } else { result.as_ref().err().cloned() },
        });
        if cancelled {
            if from_completion {
                show_completion_preview(&handle, &CompletionPreviewDto::ready(
                    completion_id, &asset, "GIF conversion cancelled", completion_asset_detail(&asset), false), completion_monitor);
            }
            return;
        }
        match result {
            Ok(gif_asset) if from_completion => show_completion_preview(
                &handle,
                &CompletionPreviewDto::ready(
                    completion_id,
                    &gif_asset,
                    "GIF Created",
                    completion_asset_detail(&gif_asset),
                    false,
                ),
                completion_monitor,
            ),
            Ok(_) => emit_notice_local(
                &handle,
                "GIF Created".into(),
                "sparkles.rectangle.stack".into(),
            ),
            Err(error) => {
                if from_completion {
                    let mut preview = CompletionPreviewDto::ready(
                        completion_id, &asset, "Could not create GIF", error.clone(), false);
                    preview.phase = "failed".into();
                    show_completion_preview(&handle, &preview, completion_monitor);
                }
                emit_error(&handle, error, None);
            }
        }
    });
    Ok(())
}

pub(crate) fn convert_asset_to_gif(
    app: &AppHandle,
    asset: &CaptureAsset,
    source_path: &std::path::Path,
    library_identity: (uuid::Uuid, uuid::Uuid),
    quality: GifQuality,
    control: &crate::gif::GifControl,
    progress: crate::gif::GifProgress<'_>,
) -> Result<CaptureAsset, String> {
    let state = app.state::<AppState>();
    control.check().map_err(|error| error.to_string())?;
    let (output, gif_width, gif_height, gif_duration) = export_gif_file(
        quality,
        source_path,
        asset.pixel_width,
        asset.pixel_height,
        asset.duration,
        control,
        progress,
    )?;
    let import_result = with_owned_gif_output(output, |output| {
        let mut context = state.library.lock().unwrap();
        if (context.expected_library_id(), context.expected_library_generation()) != library_identity {
            return Err("Library changed during GIF conversion.".into());
        }
        control.begin_commit().map_err(|error| error.to_string())?;
        progress("saving", Some(1.0));
        context
            .library_mut()
            .map_err(|error| error.to_string())
            .and_then(|library| {
                library
                    .import_file(
                        output,
                        CaptureKind::Gif,
                        "gif",
                        gif_width,
                        gif_height,
                        gif_duration.or(asset.duration),
                        asset.source_application.clone(),
                    )
                    .map_err(|e| e.to_string())
            })
    });
    let gif_asset = import_result.map_err(|error| format!("Could not save GIF: {error}"))?;
    emit_library_changed(app);
    Ok(gif_asset)
}

pub(crate) fn own_gif_export(
    path: PathBuf,
    metadata: impl FnOnce() -> Result<(i64, i64, Option<f64>), String>,
) -> Result<(tempfile::TempPath, i64, i64, Option<f64>), String> {
    // Own the completed file before any fallible post-encoding preparation.
    let output = tempfile::TempPath::try_from_path(path).map_err(|error| error.to_string())?;
    let (width, height, duration) = metadata()?;
    Ok((output, width, height, duration))
}

pub(crate) fn with_owned_gif_output<T>(
    output: tempfile::TempPath,
    import: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    // Preparation and import borrow the file; every return cleans it up.
    import(&output)
}

pub(crate) fn export_gif_file(
    quality: GifQuality,
    source_path: &std::path::Path,
    _source_width: i64,
    _source_height: i64,
    source_duration: Option<f64>,
    control: &crate::gif::GifControl,
    progress: crate::gif::GifProgress<'_>,
) -> Result<(tempfile::TempPath, i64, i64, Option<f64>), String> {
    let settings = quality.export_settings();
    let max_long_edge = settings.max_long_edge;
    let fps = settings.frames_per_second;

    #[cfg(windows)]
    {
        let (gif_path, encoded_duration) = crate::gif::export_gif_controlled(source_path, max_long_edge, fps, source_duration, control, progress)
            .map_err(|error| format!("{error:#}"))?;
        own_gif_export(gif_path, || {
            let (width, height) = if _source_width > 0 && _source_height > 0 {
                (_source_width as u32, _source_height as u32)
            } else {
                crate::gif::video_dimensions(source_path).map_err(|error| format!("{error:#}"))?
            };
            let (width, height) = crate::gif::scaled_dimensions(width, height, max_long_edge);
            Ok((i64::from(width), i64::from(height), Some(encoded_duration)))
        })
    }

    #[cfg(target_os = "macos")]
    {
        let _ = &progress;
        let (path, width, height, duration) = crate::macos_media::export_gif_controlled(source_path, max_long_edge, fps, control, progress)
            .map_err(|error| format!("{error:#}"))?;
        own_gif_export(path, || Ok((width, height, duration.or(source_duration))))
    }

    #[cfg(target_os = "linux")]
    {
        let _ = &progress;
        let (path, width, height, duration) = crate::linux_media::export_gif_controlled(source_path, max_long_edge, fps, control, progress)
            .map_err(|error| format!("{error:#}"))?;
        own_gif_export(path, || Ok((width, height, duration.or(source_duration))))
    }
}

#[cfg(test)]
mod gif_output_lifecycle_tests {
    use super::{own_gif_export, with_owned_gif_output};
    use crate::core::asset::CaptureKind;
    use crate::core::library::AssetLibrary;
    use crate::core::recording_recovery::RecordingRecoveryStore;

    #[test]
    fn completed_gif_is_removed_when_post_encoding_metadata_fails() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mp4");
        let output = directory.path().join("encoded.gif");
        std::fs::write(&source, b"original MP4").unwrap();
        std::fs::write(&output, b"completed GIF").unwrap();

        let result = own_gif_export(output.clone(), || {
            assert_eq!(std::fs::read(&output).unwrap(), b"completed GIF");
            Err("source metadata unavailable".to_string())
        });

        assert_eq!(result.unwrap_err(), "source metadata unavailable");
        assert!(!output.exists());
        assert_eq!(std::fs::read(source).unwrap(), b"original MP4");
    }

    #[test]
    fn recording_prepare_import_failure_removes_gif_and_preserves_mp4() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mp4");
        let output = directory.path().join("encoded.gif");
        let recovery_root = directory.path().join("recovery");
        std::fs::write(&source, b"original MP4").unwrap();
        std::fs::write(&output, b"completed GIF").unwrap();
        let recovery = RecordingRecoveryStore::new(recovery_root.clone());
        let mut pending = recovery.persist(&source, 64, 48, Some(1.0)).unwrap();
        let recovered_mp4 = recovery.validate_video(&pending).unwrap();
        let manifest = recovery_root.join(format!("{}.json", pending.id.simple()));
        std::fs::remove_file(&manifest).unwrap();
        std::fs::create_dir(&manifest).unwrap();
        let (owned, _, _, _) =
            own_gif_export(output.clone(), || Ok((64, 48, Some(1.0)))).unwrap();

        let result = with_owned_gif_output(owned, |gif| {
            recovery
                .prepare_import(&mut pending, CaptureKind::Gif, gif)
                .map_err(|error| error.to_string())?;
            Err::<(), _>("unexpected successful preparation".to_string())
        });

        assert!(result.is_err());
        assert_ne!(result.unwrap_err(), "unexpected successful preparation");
        assert!(!output.exists());
        assert_eq!(std::fs::read(source).unwrap(), b"original MP4");
        assert_eq!(std::fs::read(recovered_mp4).unwrap(), b"original MP4");
    }

    #[test]
    fn library_import_failure_removes_completed_gif_without_touching_source() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mp4");
        let output = directory.path().join("encoded.gif");
        let library_root = directory.path().join("library");
        std::fs::write(&source, b"original MP4").unwrap();
        std::fs::write(&output, b"completed GIF").unwrap();
        let mut library = AssetLibrary::open(library_root.clone()).unwrap();
        let index = library_root.join("library.json");
        if index.exists() {
            std::fs::remove_file(&index).unwrap();
        }
        std::fs::create_dir(index).unwrap();
        let (owned, _, _, _) =
            own_gif_export(output.clone(), || Ok((64, 48, Some(1.0)))).unwrap();

        let result = with_owned_gif_output(owned, |gif| {
            library
                .import_file(gif, CaptureKind::Gif, "gif", 64, 48, Some(1.0), None)
                .map_err(|error| error.to_string())
        });

        assert!(result.is_err());
        assert!(!output.exists());
        assert!(library.all_assets(false).is_empty());
        assert_eq!(std::fs::read(source).unwrap(), b"original MP4");
    }

    #[test]
    fn successful_import_keeps_gif_until_copy_and_then_removes_temporary_output() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mp4");
        let output = directory.path().join("encoded.gif");
        std::fs::write(&source, b"original MP4").unwrap();
        std::fs::write(&output, b"completed GIF").unwrap();
        let mut library = AssetLibrary::open(directory.path().join("library")).unwrap();
        let (owned, _, _, _) =
            own_gif_export(output.clone(), || Ok((64, 48, Some(1.0)))).unwrap();
        assert!(output.exists());

        let asset = with_owned_gif_output(owned, |gif| {
            assert_eq!(std::fs::read(gif).unwrap(), b"completed GIF");
            library
                .import_file(gif, CaptureKind::Gif, "gif", 64, 48, Some(1.0), None)
                .map_err(|error| error.to_string())
        })
        .unwrap();

        assert!(!output.exists());
        assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), b"completed GIF");
        assert_eq!(std::fs::read(source).unwrap(), b"original MP4");
    }
}
