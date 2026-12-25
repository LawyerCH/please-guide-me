//! Capture confirmation, annotation staging, and saved-capture presentation.
use super::*;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrepareCaptureAnnotationRequest {
    selection: RectDto,
    document_json: String,
}

#[tauri::command]
pub fn prepare_capture_annotation(
    window: WebviewWindow,
    app: AppHandle,
    request: PrepareCaptureAnnotationRequest,
) -> Result<String, String> {
    let document = AnnotationDocument::from_json(&request.document_json)?;
    let state = app.state::<AppState>();
    let mut capture = state.capture.lock().unwrap();
    stage_capture_annotation(&mut capture, window.label(), Rect::new(
        request.selection.x, request.selection.y, request.selection.width, request.selection.height,
    ), document)
}

pub(crate) fn stage_capture_annotation(
    capture: &mut crate::state::CaptureFlow,
    owner: &str,
    selection: Rect,
    document: AnnotationDocument,
) -> Result<String, String> {
    let session = capture
        .session
        .as_mut()
        .filter(|session| {
            session
                .overlay_labels
                .iter()
                .any(|label| label == owner)
        })
        .ok_or_else(|| {
            "This command is only available from the active capture overlay.".to_string()
        })?;
    validate_staged_capture_annotation(&session.display, selection, &document)?;
    let token = uuid::Uuid::new_v4();
    session.annotation = Some(StagedCaptureAnnotation {
        token,
        selection,
        document,
    });
    Ok(token.to_string())
}

#[tauri::command]
pub fn confirm_capture(
    window: WebviewWindow,
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let pin_on_top = match request.headers().get("x-kiri-pin-on-top") {
        None => false,
        Some(value) if value == "false" => false,
        Some(value) if value == "true" => true,
        Some(_) => return Err("The capture pin action is invalid.".into()),
    };
    let annotation_token = request
        .headers()
        .get("x-kiri-annotation-token")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| uuid::Uuid::parse_str(value).ok())
        .ok_or_else(|| "The capture annotation snapshot is invalid.".to_string())?;
    let png = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes.as_slice(),
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("The capture image must use the binary IPC payload.".into())
        }
    };
    if png.is_empty() {
        return Err("The capture image is empty.".into());
    }

    let state = app.state::<AppState>();
    let (capture_id, max_width, max_height, staged, display) = {
        let capture = state.capture.lock().unwrap();
        let session = capture
            .session
            .as_ref()
            .ok_or_else(|| "No active capture session.".to_string())?;
        if !session
            .overlay_labels
            .iter()
            .any(|label| label == window.label())
        {
            return Err("Capture confirmation is only available to its overlay.".into());
        }
        let staged = session
            .annotation
            .as_ref()
            .filter(|staged| staged.token == annotation_token)
            .cloned()
            .ok_or_else(|| {
                "The capture annotation snapshot changed before confirmation.".to_string()
            })?;
        (
            session.capture_id,
            session.display.pixel_width,
            session.display.pixel_height,
            staged,
            session.display.clone(),
        )
    };
    // Validate the complete PNG before consuming the active session or writing
    // to the clipboard/library. This also bounds decoder allocation by the
    // dimensions of the frozen display that owns the request.
    let pixel_size = validate_capture_png(png, max_width, max_height)?;
    log::info!(
        "confirm_capture: validated capture_id={} bytes={} pixels={}x{}",
        capture_id,
        png.len(),
        pixel_size.0,
        pixel_size.1
    );
    let editable_project = if staged.document.has_marks() {
        if (
            i64::from(staged.document.source_pixels.width),
            i64::from(staged.document.source_pixels.height),
        ) != pixel_size
        {
            return Err("The annotation document does not match the captured image.".to_string());
        }
        let source =
            crop_annotation_source(&display, staged.selection, staged.document.source_pixels)?;
        Some((source, staged.document.clone()))
    } else {
        None
    };
    let _transition = state.library_transition.lock().unwrap();
    let has_pending = state.pending_capture_completion.lock().unwrap().is_some();
    // Errors must be visible: show the library window before emitting.
    let (session, session_feedback) =
        match save_capture_confirmation(&state.capture, has_pending, capture_id, annotation_token,
            |session| confirm_capture_inner(&app, &state, session, png, pixel_size, editable_project, CaptureCopy::Immediate),
            |session| invalidate_capture_resources(&app, session)) {
            Ok(completed) => completed,
            Err(error) => {
                if let Some(window) = app.get_webview_window("library") {
                    let _ = window.show();
                }
                if capture_failure_requires_global_error(error.copied) {
                    emit_error(&app, error.message.clone(), None);
                }
                return Err(error.message);
            }
        };
    let mut pending = state.pending_capture_completion.lock().unwrap();
    log::info!(
        "confirm_capture: completion queued until overlay destruction labels={}",
        session.overlay_labels.len()
    );
    if let Some(id) = session_feedback.preview.asset_id.as_ref().and_then(|id| uuid::Uuid::parse_str(id).ok()) {
        state.capture_pin_placements.lock().unwrap().remember(id,
            crate::core::pin_placement::CapturePinPlacement::new(
                display.screen_frame, staged.selection, display.backing_scale, pixel_size,
            ));
    }
    *pending = Some(PendingCaptureCompletion {
        session,
        preview: session_feedback.preview,
        monitor: session_feedback.monitor,
        pin_on_top,
    });
    drop(pending);
    // A native close during saving already delivered its Destroyed event.
    // Only reconcile that gone owner here; a live caller must still receive
    // its IPC response before the renderer closes it (WebView2).
    if app.get_webview_window(window.label()).is_none() {
        finalize_confirmed_capture_after_overlay_destroyed(&app, window.label());
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct CaptureConfirmationFailure {
    pub(crate) message: String,
    pub(crate) copied: bool,
}

pub(crate) fn save_capture_confirmation<T>(
    capture: &std::sync::Mutex<crate::state::CaptureFlow>,
    has_pending: bool,
    capture_id: uuid::Uuid,
    annotation_token: uuid::Uuid,
    save: impl FnOnce(&CaptureSession) -> Result<T, CaptureConfirmationFailure>,
    invalidate: impl FnOnce(&CaptureSession),
) -> Result<(CaptureSession, T), CaptureConfirmationFailure> {
    // The caller holds library_transition for this entire transaction. Check
    // completion before any clipboard/library work, and release both state
    // mutexes before calling native APIs or doing disk I/O.
    if has_pending {
        return Err(CaptureConfirmationFailure {
            message: "The previous capture is still completing.".into(), copied: false,
        });
    }
    let session = {
        let capture = capture.lock().unwrap();
        if capture.session.as_ref().is_none_or(|session| {
            session.capture_id != capture_id
                || session.annotation.as_ref().is_none_or(|staged| staged.token != annotation_token)
        }) {
            return Err(CaptureConfirmationFailure {
                message: "The capture session changed before confirmation.".into(), copied: false,
            });
        }
        capture.session.as_ref().unwrap().clone()
    };
    let feedback = save(&session)?;
    // A failed save leaves the original session, staged marks and resources
    // untouched. After durable saving, consume only this capture: a destroyed
    // owner or newer staged token must never turn success into a retry that
    // imports the same image twice, or resurrect an already closed session.
    {
        let mut capture = capture.lock().unwrap();
        if capture.session.as_ref().is_some_and(|active| active.capture_id == capture_id) {
            capture.session.take();
        }
    }
    invalidate(&session);
    log::info!("confirm_capture: session consumed capture_id={}", session.capture_id);
    Ok((session, feedback))
}

pub(crate) struct CaptureCompletionFeedback {
    preview: CompletionPreviewDto,
    monitor: Option<Monitor>,
}

pub(crate) fn capture_failure_requires_global_error(copied: bool) -> bool {
    !copied
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureCopy {
    Immediate,
    AfterEdit,
}

impl CaptureCopy {
    pub(crate) fn copy_now(self, write: impl FnOnce() -> bool) -> bool {
        self == Self::Immediate && write()
    }
}

pub(crate) fn confirm_capture_inner(
    app: &AppHandle,
    state: &AppState,
    session: &CaptureSession,
    png: &[u8],
    pixel_size: (i64, i64),
    editable_project: Option<(Vec<u8>, AnnotationDocument)>,
    copy: CaptureCopy,
) -> Result<CaptureCompletionFeedback, CaptureConfirmationFailure> {
    log::info!("confirm_capture: bytes={}", png.len());

    let completion_monitor = session.overlay_labels.iter().find_map(|label| {
        app.get_webview_window(label)
            .and_then(|window| window.current_monitor().ok().flatten())
    });
    let copied = copy.copy_now(|| match platform::write_image_to_clipboard(png) {
        Ok(()) => {
            log::info!("confirm_capture: clipboard write complete");
            true
        }
        Err(error) => {
            log::error!("confirm_capture: clipboard write failed: {error}");
            false
        }
    });

    let (pixel_width, pixel_height) = pixel_size;
    let mut context = state.library.lock().unwrap();
    let library = match context.library_mut() {
        Ok(library) => library,
        Err(error) => {
            if copied {
                emit_notice_on_monitor(
                    app,
                    "Copied, but could not save".into(),
                    "exclamationmark.triangle.fill".into(),
                    completion_monitor,
                );
            }
            return Err(CaptureConfirmationFailure {
                message: error.to_string(),
                copied,
            });
        }
    };
    let import_result = match editable_project {
        Some((source, document)) => serde_json::to_value(document)
            .map_err(|_| "The annotation document could not be encoded.".to_string())
            .and_then(|document| {
                library
                    .import_data_with_annotation_project(
                        png,
                        CaptureKind::Image,
                        "png",
                        pixel_width,
                        pixel_height,
                        None,
                        session.source_application.clone(),
                        None,
                        &source,
                        &document,
                    )
                    .map_err(|error| error.to_string())
            }),
        None => library
            .import_data(
                png,
                CaptureKind::Image,
                "png",
                pixel_width,
                pixel_height,
                None,
                session.source_application.clone(),
                None,
            )
            .map_err(|error| error.to_string()),
    };
    let import_result = import_result.map(|asset| {
        let version = crate::ocr_source::OcrImageVersion::new(&context, asset.id, asset.ocr_revision);
        (asset, version)
    });
    drop(context);
    let (asset, ocr_version) = match import_result {
        Ok(saved) => saved,
        Err(error) => {
            if copied {
                emit_notice_on_monitor(
                    app,
                    "Copied, but could not save".into(),
                    "exclamationmark.triangle.fill".into(),
                    completion_monitor,
                );
            }
            return Err(CaptureConfirmationFailure {
                message: error,
                copied,
            });
        }
    };
    emit_library_changed(app);
    // The original may contain details the user is about to mask. Index only
    // the committed editing result when the explicit Annotate path is taken.
    if copy == CaptureCopy::Immediate && png.len() <= crate::ocr_source::MAX_PREPARED_PNG_BYTES {
        state.screenshot_ocr.enqueue(app, ocr_version);
    }
    log::info!(
        "confirm_capture: library import complete asset_id={} copied={}",
        asset.id,
        copied
    );

    let title = if copy == CaptureCopy::AfterEdit {
        "Original saved locally. Not copied yet."
    } else if copied {
        "Copied and Saved"
    } else {
        "Saved — Copy Failed"
    };
    let mut preview = CompletionPreviewDto::ready(
        uuid::Uuid::new_v4().to_string(), &asset, title, completion_asset_detail(&asset), copied,
    );
    preview.copy_deferred = copy == CaptureCopy::AfterEdit;
    Ok(CaptureCompletionFeedback { preview, monitor: completion_monitor })
}

/// Saves pixels assembled internally by the bounded scrolling document.
/// Never accepts a renderer-provided image or relaxes normal capture IPC limits.
pub(crate) fn save_scroll_capture(
    app: &AppHandle, session: &CaptureSession, png: &[u8], size: (u32, u32),
    copy: CaptureCopy,
) -> Result<CompletionPreviewDto, String> {
    let state = app.state::<AppState>();
    let _transition = state.library_transition.lock().unwrap();
    confirm_capture_inner(app, &state, session, png,
        (i64::from(size.0), i64::from(size.1)), None, copy)
        .map(|feedback| feedback.preview)
        .map_err(|failure| failure.message)
}

/// Finalizes a successful capture only after its owner WebView has gone away.
/// This callback runs outside the synchronous confirmation IPC, so creating
/// the completion preview cannot prevent WebView2 from delivering that IPC
/// response. The first destroyed overlay also closes any peers on other
/// monitors; the last one presents feedback and restores the capture origin.
pub(crate) fn finalize_confirmed_capture_after_overlay_destroyed(app: &AppHandle, label: &str) {
    let state = app.state::<AppState>();
    let (remaining_labels, completed) = {
        let mut slot = state.pending_capture_completion.lock().unwrap();
        let Some(pending) = slot.as_mut() else {
            return;
        };
        if !pending
            .session
            .overlay_labels
            .iter()
            .any(|owner| owner == label)
        {
            return;
        }
        pending
            .session
            .overlay_labels
            .retain(|owner| owner != label && app.get_webview_window(owner).is_some());
        let remaining_labels = pending.session.overlay_labels.clone();
        let completed = if remaining_labels.is_empty() {
            slot.take()
        } else {
            None
        };
        (remaining_labels, completed)
    };

    for owner in remaining_labels {
        if let Some(window) = app.get_webview_window(&owner) {
            if let Err(error) = window.close() {
                log::error!("confirm_capture: peer overlay close failed label={owner}: {error}");
            }
        }
    }

    if let Some(completed) = completed {
        restore_focus(app, &completed.session);
        present_saved_capture(app, completed.preview, completed.monitor, completed.pin_on_top);
        log::info!("confirm_capture: completion flow returned after overlay destruction");
    }
}

pub(crate) const EDITOR_OPEN_FAILED: &str = "Saved. Could not open the editor.";

/// Only the explicit scrolling Annotate action opens this saved asset. If
/// window creation fails, retry from the card without copying or importing it.
pub(crate) fn edit_saved_capture(
    app: &AppHandle,
    mut preview: CompletionPreviewDto,
    monitor: Option<Monitor>,
) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = match preview.asset_id.clone() {
            Some(id) => open_editor(app.clone(), id, None, Some(EditorCopyIntent::Deferred)).await,
            None => Err("The saved screenshot is unavailable.".into()),
        };
        if let Err(error) = result {
            log::error!("capture completion: editor failed: {error}");
            preview.title = EDITOR_OPEN_FAILED.into();
            show_completion_preview(&app, &preview, monitor);
        }
    });
}

/// Presents an already-saved capture after its capture windows have gone away
/// and the source application has been restored. A failed pin retries the
/// existing asset through its completion card rather than importing it again.
pub(crate) fn present_saved_capture(
    app: &AppHandle,
    preview: CompletionPreviewDto,
    monitor: Option<Monitor>,
    pin_on_top: bool,
) {
    if !pin_on_top {
        show_completion_preview(app, &preview, monitor);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut preview = preview;
        let result = match preview.asset_id.clone() {
            Some(id) => open_pinned_screenshot(app.clone(), id).await,
            None => Err("The saved screenshot is unavailable.".into()),
        };
        if let Err(error) = result {
            log::error!("capture completion: pin failed: {error}");
            preview.title = "Could not pin this screenshot.".into();
            show_completion_preview(&app, &preview, monitor);
        } else if !preview.copied {
            emit_notice_on_monitor(
                &app,
                "Saved — Copy Failed".into(),
                "exclamationmark.triangle.fill".into(),
                monitor,
            );
        }
    });
}

pub(crate) fn validate_staged_capture_annotation(
    display: &crate::capture::CapturedDisplay,
    selection: Rect,
    document: &AnnotationDocument,
) -> Result<(), String> {
    let values = [
        selection.x,
        selection.y,
        selection.width,
        selection.height,
        display.screen_frame.width,
        display.screen_frame.height,
    ];
    if values.iter().any(|value| !value.is_finite())
        || selection.x < 0.0
        || selection.y < 0.0
        || selection.width <= 0.0
        || selection.height <= 0.0
        || selection.x + selection.width > display.screen_frame.width + 0.01
        || selection.y + selection.height > display.screen_frame.height + 0.01
        || (document.canvas.width - selection.width).abs() > 0.01
        || (document.canvas.height - selection.height).abs() > 0.01
    {
        return Err("The annotation selection is invalid.".into());
    }
    let scale_x = display.pixel_width as f64 / display.screen_frame.width;
    let scale_y = display.pixel_height as f64 / display.screen_frame.height;
    let expected_width = (selection.width * scale_x).round();
    let expected_height = (selection.height * scale_y).round();
    if expected_width != f64::from(document.source_pixels.width)
        || expected_height != f64::from(document.source_pixels.height)
    {
        return Err("The annotation source dimensions are invalid.".into());
    }
    Ok(())
}

pub(crate) fn crop_annotation_source(
    display: &crate::capture::CapturedDisplay,
    selection: Rect,
    expected: AnnotationPixelSize,
) -> Result<Vec<u8>, String> {
    validate_capture_png(
        display.png_data.as_ref(),
        display.pixel_width,
        display.pixel_height,
    )?;
    let image =
        image::load_from_memory_with_format(display.png_data.as_ref(), image::ImageFormat::Png)
            .map_err(|_| "The frozen capture image is invalid.".to_string())?;
    let width = expected.width;
    let height = expected.height;
    if width == 0 || height == 0 || width > image.width() || height > image.height() {
        return Err("The annotation source dimensions are invalid.".into());
    }
    let scale_x = image.width() as f64 / display.screen_frame.width;
    let scale_y = image.height() as f64 / display.screen_frame.height;
    let max_left = image.width() - width;
    let max_top = image.height() - height;
    let left = (selection.x * scale_x)
        .round()
        .clamp(0.0, f64::from(max_left)) as u32;
    let top = (selection.y * scale_y)
        .round()
        .clamp(0.0, f64::from(max_top)) as u32;
    let cropped = image.crop_imm(left, top, width, height);
    let mut output = std::io::Cursor::new(Vec::new());
    cropped
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|_| "The editable screenshot source could not be prepared.".to_string())?;
    Ok(output.into_inner())
}
