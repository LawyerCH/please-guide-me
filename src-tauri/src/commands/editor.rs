//! Editor save, annotation and asset metadata edit commands.

use super::*;

// ---------------------------------------------------------------------------
// Editor command
// ---------------------------------------------------------------------------

pub(crate) const EDITOR_ACTION_INVALID_ERROR: &str = "The editor save action is invalid.";
pub(crate) const EDITOR_SAVE_ERROR: &str = "The edited image could not be saved to the selected file.";
pub(crate) const EDITOR_REVISION_MISMATCH_ERROR: &str = "The screenshot changed after the editor opened.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorSaveAction {
    Save,
    SaveAndCopy,
    SaveAs,
}

pub(crate) fn parse_editor_save_action(
    value: Option<&str>,
    has_save_token: bool,
) -> Result<EditorSaveAction, String> {
    match (value, has_save_token) {
        (Some("save"), false) => Ok(EditorSaveAction::Save),
        (Some("save-and-copy"), false) => Ok(EditorSaveAction::SaveAndCopy),
        (Some("save-as"), true) => Ok(EditorSaveAction::SaveAs),
        _ => Err(EDITOR_ACTION_INVALID_ERROR.into()),
    }
}

pub(crate) fn write_editor_save(path: &Path, png: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or_else(|| EDITOR_SAVE_ERROR.to_string())?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".kiri-export-")
        .suffix(".tmp")
        .tempfile_in(parent)
        .map_err(|_| EDITOR_SAVE_ERROR.to_string())?;
    std::io::Write::write_all(temporary.as_file_mut(), png)
        .and_then(|_| std::io::Write::flush(temporary.as_file_mut()))
        .and_then(|_| temporary.as_file().sync_all())
        .map_err(|_| EDITOR_SAVE_ERROR.to_string())?;
    temporary
        .persist(path)
        .map_err(|_| EDITOR_SAVE_ERROR.to_string())?;
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationProjectDto {
    revision_sha256: String,
    state: EditorAnnotationState,
    document_json: Option<String>,
    read_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorUpdateDto {
    revision_sha256: String,
    action_succeeded: bool,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorCropPixels {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) fn require_editor_window(window: &WebviewWindow, id: &uuid::Uuid) -> Result<(), String> {
    let expected = format!("editor-{}", id.to_string().to_lowercase());
    if window.label() == expected {
        Ok(())
    } else {
        Err("This command is only available from the matching screenshot editor.".into())
    }
}

pub(crate) fn editor_window_id(window: &WebviewWindow) -> Result<uuid::Uuid, String> {
    let raw_id = window
        .label()
        .strip_prefix("editor-")
        .ok_or_else(|| "This command is only available from a screenshot editor.".to_string())?;
    let id = uuid::Uuid::parse_str(raw_id)
        .map_err(|_| "This command is only available from a screenshot editor.".to_string())?;
    require_editor_window(window, &id)?;
    Ok(id)
}

pub(crate) fn editor_save_destination(
    destinations: &HashMap<String, ApprovedEditorSave>,
    window_label: &str,
    token: Option<uuid::Uuid>,
) -> Result<Option<PathBuf>, String> {
    let approved = destinations.get(window_label);
    match (token, approved) {
        (None, _) => Ok(None),
        (Some(token), Some(approved)) if approved.token == token => Ok(Some(approved.path.clone())),
        (Some(_), _) => Err("The selected save destination is no longer authorized.".into()),
    }
}

pub(crate) fn commit_editor_update<T, E>(
    mutation: impl FnOnce() -> Result<T, E>,
    committed_action: impl FnOnce() -> bool,
) -> Result<(T, bool), E> {
    let revision = mutation()?;
    Ok((revision, committed_action()))
}

pub(crate) fn is_annotation_revision(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn validate_editor_annotation_document(
    document: &AnnotationDocument,
    expected_size: (i64, i64),
) -> Result<(), String> {
    document.validate_for_image_pixels(expected_size.0, expected_size.1)
}

pub(crate) fn crop_editor_source(
    source_png: &[u8],
    expected_size: (i64, i64),
    crop: EditorCropPixels,
) -> Result<Vec<u8>, String> {
    if validate_capture_png(source_png, expected_size.0, expected_size.1)? != expected_size {
        return Err("The editable screenshot source dimensions changed unexpectedly.".into());
    }
    if crop.width == 0
        || crop.height == 0
        || u64::from(crop.x) + u64::from(crop.width) > expected_size.0 as u64
        || u64::from(crop.y) + u64::from(crop.height) > expected_size.1 as u64
    {
        return Err("The crop area is invalid.".into());
    }
    let image = image::load_from_memory_with_format(source_png, image::ImageFormat::Png)
        .map_err(|_| "The editable screenshot source is invalid.".to_string())?;
    let cropped = image.crop_imm(crop.x, crop.y, crop.width, crop.height);
    let mut output = std::io::Cursor::new(Vec::new());
    cropped
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|_| "The cropped screenshot source could not be prepared.".to_string())?;
    Ok(output.into_inner())
}

#[tauri::command]
pub fn get_asset_annotation_project(
    window: WebviewWindow,
    app: AppHandle,
    id: String,
) -> Result<AnnotationProjectDto, String> {
    let parsed =
        uuid::Uuid::parse_str(&id).map_err(|_| "The edited asset id is invalid.".to_string())?;
    require_editor_window(&window, &parsed)?;
    let state = app.state::<AppState>();
    let (snapshot, expected_size, read_only) = {
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .ok_or_else(|| "The edited asset could not be found.".to_string())?;
        if asset.kind != CaptureKind::Image {
            return Err("Only image captures can be edited.".into());
        }
        let expected_size = (asset.pixel_width, asset.pixel_height);
        let read_only = asset.ocr_text.is_some();
        let snapshot = library
            .load_editor_snapshot(&parsed)
            .map_err(|error| error.to_string())?;
        (snapshot, expected_size, read_only)
    };
    let document_json = snapshot
        .document
        .map(|document| {
            let document_json = serde_json::to_string(&document)
                .map_err(|_| "The annotation document could not be decoded.".to_string())?;
            let document = AnnotationDocument::from_json(&document_json)?;
            validate_editor_annotation_document(&document, expected_size)?;
            String::from_utf8(document.to_json()?)
                .map_err(|_| "The annotation document could not be decoded.".to_string())
        })
        .transpose()?;
    Ok(AnnotationProjectDto {
        revision_sha256: snapshot.revision_sha256,
        state: snapshot.state,
        document_json,
        read_only,
    })
}

#[tauri::command]
pub async fn prepare_asset_annotation(
    window: WebviewWindow,
    app: AppHandle,
    id: String,
    document_json: String,
    revision_sha256: String,
    crop_pixels: Option<EditorCropPixels>,
) -> Result<String, String> {
    let parsed =
        uuid::Uuid::parse_str(&id).map_err(|_| "The edited asset id is invalid.".to_string())?;
    require_editor_window(&window, &parsed)?;
    let document = AnnotationDocument::from_json(&document_json)?;
    let state = app.state::<AppState>();
    if !is_annotation_revision(&revision_sha256) {
        return Err("The editor source revision is invalid.".into());
    }
    let (expected_size, source_png) = {
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .ok_or_else(|| "The edited asset could not be found.".to_string())?;
        if asset.kind != CaptureKind::Image {
            return Err("Only image captures can be edited.".into());
        }
        let snapshot = library
            .load_editor_snapshot(&parsed)
            .map_err(|error| error.to_string())?;
        if snapshot.revision_sha256 != revision_sha256 {
            return Err(EDITOR_REVISION_MISMATCH_ERROR.into());
        }
        ((asset.pixel_width, asset.pixel_height), snapshot.source)
    };
    let replacement_source_png = match crop_pixels {
        Some(crop) => Some(
            tauri::async_runtime::spawn_blocking(move || {
                crop_editor_source(&source_png, expected_size, crop)
            })
            .await
            .map_err(|_| "The cropped screenshot source could not be prepared.".to_string())??,
        ),
        None => None,
    };
    let output_size = crop_pixels
        .map(|crop| (i64::from(crop.width), i64::from(crop.height)))
        .unwrap_or(expected_size);
    validate_editor_annotation_document(&document, output_size)?;
    let token = uuid::Uuid::new_v4();
    state.editor_annotations.lock().unwrap().insert(
        window.label().to_string(),
        StagedEditorAnnotation {
            token,
            document,
            replacement_source_png,
            output_size,
            revision_sha256,
        },
    );
    Ok(token.to_string())
}

#[tauri::command]
pub fn update_asset(
    window: WebviewWindow,
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<EditorUpdateDto, String> {
    let parsed = request
        .headers()
        .get("x-kiri-asset-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| uuid::Uuid::parse_str(value).ok())
        .ok_or_else(|| "The edited asset id is invalid.".to_string())?;
    require_editor_window(&window, &parsed)?;
    let annotation_token = request
        .headers()
        .get("x-kiri-annotation-token")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| uuid::Uuid::parse_str(value).ok())
        .ok_or_else(|| "The editor annotation snapshot is invalid.".to_string())?;
    let editor_action = request
        .headers()
        .get("x-kiri-editor-action")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let save_token = request
        .headers()
        .get("x-kiri-save-token")
        .map(|value| {
            value
                .to_str()
                .map_err(|_| "The save authorization is invalid.".to_string())
                .and_then(|value| {
                    uuid::Uuid::parse_str(value)
                        .map_err(|_| "The save authorization is invalid.".to_string())
                })
        })
        .transpose()?;
    let editor_action = parse_editor_save_action(editor_action.as_deref(), save_token.is_some())?;
    let png = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) if !bytes.is_empty() => bytes.as_slice(),
        tauri::ipc::InvokeBody::Raw(_) => return Err("The edited image is empty.".into()),
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("The edited image must use the binary IPC payload.".into())
        }
    };

    let state = app.state::<AppState>();
    let current_size = {
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .ok_or_else(|| "The edited asset could not be found.".to_string())?;
        if asset.kind != CaptureKind::Image {
            return Err("Only image captures can be edited.".into());
        }
        (asset.pixel_width, asset.pixel_height)
    };
    let mut annotations = state.editor_annotations.lock().unwrap();
    let staged = annotations
        .get(window.label())
        .filter(|staged| staged.token == annotation_token)
        .cloned()
        .ok_or_else(|| "The editor annotation snapshot changed before saving.".to_string())?;
    if staged.replacement_source_png.is_none() && staged.output_size != current_size {
        return Err("The edited image dimensions changed unexpectedly.".into());
    }
    if validate_capture_png(png, staged.output_size.0, staged.output_size.1)? != staged.output_size
    {
        return Err("The edited image dimensions changed unexpectedly.".into());
    }
    validate_editor_annotation_document(&staged.document, staged.output_size)?;
    let mut destinations = state.editor_save_destinations.lock().unwrap();
    let save_path = editor_save_destination(&destinations, window.label(), save_token)?;
    let store = app.state::<crate::protocol::ProtocolStore>();
    let document_value = serde_json::to_value(&staged.document)
        .map_err(|_| "The annotation document could not be encoded.".to_string())?;
    if editor_action == EditorSaveAction::SaveAs {
        let current_revision = {
            let mut context = state.library.lock().unwrap();
            let library = context.library().map_err(|error| error.to_string())?;
            library
                .load_editor_snapshot(&parsed)
                .map_err(|error| error.to_string())?
                .revision_sha256
        };
        if current_revision != staged.revision_sha256 {
            return Err(EDITOR_REVISION_MISMATCH_ERROR.into());
        }
        annotations.remove(window.label());
        if save_token.is_some() {
            destinations.remove(window.label());
        }
        drop(destinations);
        drop(annotations);
        let action_succeeded = save_path
            .as_ref()
            .is_some_and(|path| write_editor_save(path, png).is_ok());
        return Ok(EditorUpdateDto {
            revision_sha256: current_revision,
            action_succeeded,
        });
    }
    let mutation: Result<_, LibraryLocationError> = commit_editor_update(
        || {
            crate::protocol::with_thumbnail_invalidation(&store, parsed, || {
                let mut context = state.library.lock().unwrap();
                let library = context.library_mut()?;
                let saved = if let Some(source_png) = staged.replacement_source_png.as_deref() {
                    library.save_editor_cropped_snapshot(
                        &parsed,
                        &staged.revision_sha256,
                        png,
                        source_png,
                        staged.output_size,
                        staged.document.has_marks().then_some(&document_value),
                    )?
                } else {
                    library.save_editor_snapshot(
                        &parsed,
                        &staged.revision_sha256,
                        png,
                        staged.document.has_marks().then_some(&document_value),
                    )?
                };
                let revision = library.load_editor_snapshot(&parsed)?.revision_sha256;
                let version = crate::ocr_source::OcrImageVersion::new(&context, parsed, saved.ocr_revision);
                Ok::<_, LibraryLocationError>((revision, version))
            })
        },
        || {
            annotations.remove(window.label());
            if save_token.is_some() {
                destinations.remove(window.label());
            }
            drop(destinations);
            drop(annotations);

            debug_assert!(save_path.is_none());
            // Keep the commit and its revision on clipboard failure. No
            // additional render or re-read may substitute the original pixels.
            editor_action != EditorSaveAction::SaveAndCopy || platform::write_image_to_clipboard(png).is_ok()
        },
    );
    let ((revision_sha256, version), action_succeeded) = match mutation {
        Ok(result) => result,
        Err(LibraryLocationError::Library(AssetLibraryError::AnnotationRevisionMismatch)) => {
            return Err(EDITOR_REVISION_MISMATCH_ERROR.into())
        }
        Err(error) => return Err(error.to_string()),
    };
    emit_asset_content_changed(&app, &parsed);
    emit_library_changed(&app);
    if editor_action == EditorSaveAction::SaveAndCopy && png.len() <= crate::ocr_source::MAX_PREPARED_PNG_BYTES {
        state.screenshot_ocr.enqueue(&app, version);
    }
    Ok(EditorUpdateDto {
        revision_sha256,
        action_succeeded,
    })
}

#[tauri::command]
pub fn retry_editor_copy(
    window: WebviewWindow,
    app: AppHandle,
    revision_sha256: String,
) -> Result<bool, String> {
    let id = editor_window_id(&window)?;
    if !is_annotation_revision(&revision_sha256) {
        return Err(EDITOR_REVISION_MISMATCH_ERROR.into());
    }
    let state = app.state::<AppState>();
    let png = {
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        library.editor_rendered_at_revision(&id, &revision_sha256).map_err(|error| match error {
            AssetLibraryError::AnnotationRevisionMismatch => EDITOR_REVISION_MISMATCH_ERROR.into(),
            other => other.to_string(),
        })?
    };
    Ok(platform::write_image_to_clipboard(&png).is_ok())
}

/// Update the display title and the managed asset's actual file name together.
#[tauri::command]
pub async fn rename_asset(app: AppHandle, id: String, title: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || rename_asset_inner(app, id, title))
        .await.map_err(|error| error.to_string())?
}

pub(crate) fn rename_asset_inner(app: AppHandle, id: String, title: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let trimmed = title.trim().to_string();
    let state = app.state::<AppState>();
    // Existing thumbnail generation retains a path after releasing the library
    // lock. Share its barrier, preserving all cached ID-keyed thumbnails.
    let result = crate::protocol::with_thumbnail_invalidations(&app.state::<crate::protocol::ProtocolStore>(), &[], || -> Result<_, String> {
        let mut context = state.library.lock().unwrap();
        // Conversion start follows the same library -> conversion-map order.
        if state.gif_conversions.lock().unwrap().get(&parsed).is_some_and(|job| job.is_converting) {
            return Err("Wait for GIF conversion to finish before renaming.".into());
        }
        Ok(context.library_mut().map_err(|error| error.to_string())?
            .rename_file(if trimmed.is_empty() { None } else { Some(trimmed) }, &parsed))
    })?;
    // CleanupFailed is committed: the new name is valid and persisted, while
    // an old duplicate needs attention. Never hide that successful mutation.
    if result.is_ok() || matches!(result, Err(AssetLibraryError::CleanupFailed { .. } | AssetLibraryError::CommittedRenameSyncFailed)) {
        emit_library_changed(&app);
    }
    result.map_err(|error| match error {
        AssetLibraryError::InvalidFilename => "Use a valid file name.".to_string(),
        AssetLibraryError::FilenameInUse => "A file with that name already exists.".to_string(),
        AssetLibraryError::CleanupFailed { .. } => "Renamed; the old file could not be removed.".to_string(),
        AssetLibraryError::CommittedRenameSyncFailed => "Renamed; disk synchronization failed.".to_string(),
        _ => "Couldn't rename this capture.".to_string(),
    })
}

/// Applies one tag edit to the current library and returns its confirmed tags.
#[tauri::command]
pub fn edit_asset_tag(
    app: AppHandle,
    id: String,
    edit: crate::core::library::AssetTagEdit,
) -> Result<Vec<String>, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let tags = context
        .library_mut()
        .map_err(|error| error.to_string())?
        .edit_asset_tag(&parsed, edit)
        .map_err(|error| match error {
            AssetLibraryError::InvalidTagName => "Enter a tag name.".to_string(),
            AssetLibraryError::TagAlreadyExists => "This tag already exists.".to_string(),
            AssetLibraryError::TagChanged => "This tag has changed.".to_string(),
            _ => error.to_string(),
        })?;
    drop(context);
    emit_library_changed(&app);
    Ok(tags)
}

#[derive(Serialize)]
pub struct AssetTagUpdateDto {
    id: String,
    tags: Vec<String>,
}

/// Applies one tag change against the current index under the library lock.
#[tauri::command]
pub async fn edit_asset_tags(
    app: AppHandle,
    ids: Vec<String>,
    tag: String,
    action: AssetTagAction,
    showing_trash: bool,
) -> Result<Vec<AssetTagUpdateDto>, String> {
    let parsed = parse_ids(&ids)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let updated = context
            .library_mut()
            .map_err(|error| error.to_string())?
            .edit_asset_tags(&parsed, &tag, action, showing_trash)
            .map_err(|error| match error {
                AssetLibraryError::TagNotFound => "This tag no longer exists.".to_string(),
                _ => error.to_string(),
            })?;
        drop(context);
        if !updated.is_empty() {
            emit_library_changed(&app);
        }
        Ok(updated
            .into_iter()
            .map(|(id, tags)| AssetTagUpdateDto {
                id: id.to_string(),
                tags,
            })
            .collect())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn copy_capture_color(
    app: AppHandle,
    window: WebviewWindow,
    hex: String,
) -> Result<(), String> {
    if hex.len() != 7 || !hex.starts_with('#') || !hex.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) {
        return Err("Invalid color value.".into());
    }
    let state = app.state::<AppState>();
    let capture = state.capture.lock().unwrap();
    capture.session.as_ref()
        .filter(|session| session.overlay_labels.iter().any(|label| label == window.label()))
        .ok_or("Capture command is only available to its overlay.")?;
    // Keep the frozen screen and selection available for more samples. OCR's
    // copy_text deliberately completes its session and is a separate action.
    platform::write_text_to_clipboard(&hex.to_ascii_uppercase()).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn open_library(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if !matches!(window.label(), "library" | "toast") {
        return Err("This command is unavailable from this window.".into());
    }
    crate::show_library_window(&app, "recording-error-recovery")
}

#[tauri::command]
pub async fn copy_support_info(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    require_library_window(&window)?;
    let displays = app.available_monitors().ok().map(|monitors| monitors.into_iter().map(|monitor| {
        crate::support_info::DisplayInfo {
            width: monitor.size().width, height: monitor.size().height, scale: monitor.scale_factor(),
        }
    }).collect::<Vec<_>>());
    let language = crate::state::load_language(&app);
    let language = if language.is_empty() { get_locale() } else { language };
    let text = crate::support_info::report(
        &app.package_info().version.to_string(), &language, displays.as_deref(),
    );
    // Diagnostics have no capture/session side effects and contain no library data.
    platform::write_text_to_clipboard(&text).map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SupportFolder { Settings, Logs, Errors, Temporary }

#[tauri::command]
pub async fn open_support_folder(app: AppHandle, window: WebviewWindow, folder: SupportFolder) -> Result<(), String> {
    require_library_window(&window)?;
    let path = match folder {
        SupportFolder::Settings => app.path().app_config_dir().ok(),
        SupportFolder::Logs => {
            #[cfg(windows)]
            { crate::diagnostics::windows_log_dir() }
            #[cfg(not(windows))]
            { crate::state::log_dir() }
        },
        SupportFolder::Errors => crate::state::log_dir(),
        SupportFolder::Temporary => Some(std::env::temp_dir()),
    }.ok_or_else(|| "Couldn't open folder".to_string())?;
    // These fixed destinations never accept a path from the renderer. Create
    // the settings/log directory on this explicit action if it is still empty.
    let path = tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
        Ok::<_, String>(path)
    }).await.map_err(|error| error.to_string())?
        .map_err(|error| { log::warn!("Could not prepare support folder: {error}"); "Couldn't open folder".to_string() })?;
    #[cfg(target_os = "macos")]
    {
        // Reveal selects the directory in its parent. These explicit folder
        // actions should open the directory itself in Finder.
        let url = objc2_foundation::NSURL::fileURLWithPath(
            &objc2_foundation::NSString::from_str(&path.to_string_lossy()));
        if objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err("Couldn't open folder".into())
        }
    }
    #[cfg(not(target_os = "macos"))]
    { reveal_path_async(path).await }
}

#[tauri::command]
pub fn copy_text(app: AppHandle, window: WebviewWindow, text: String) -> Result<(), String> {
    platform::write_text_to_clipboard(&text).map_err(|e| e.to_string())?;
    // OCR runs inside a screen-covering always-on-top overlay. Tear that
    // capture session down before presenting confirmation, otherwise the
    // resident toast exists but remains hidden until the user closes OCR.
    cancel_capture(window, app.clone())?;
    emit_notice(&app, "Text Copied".into(), "checkmark.circle.fill".into());
    Ok(())
}
