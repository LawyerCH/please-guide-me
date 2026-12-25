//! Capture PNG validation, save dialog, and focus restoration.
use super::*;

pub(crate) const CAPTURE_PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
pub(crate) const CAPTURE_PNG_END: &[u8; 12] = b"\0\0\0\0IEND\xaeB`\x82";
pub(crate) const CAPTURE_PNG_SIZE_SLACK: u64 = 1024 * 1024;
pub(crate) const CAPTURE_PNG_DECODE_BYTES_PER_PIXEL: u64 = 8;

pub(crate) fn capture_png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 33
        || !png.starts_with(CAPTURE_PNG_SIGNATURE)
        || png.get(8..12)? != 13_u32.to_be_bytes()
        || png.get(12..16)? != b"IHDR"
    {
        return None;
    }
    let width = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

pub(crate) fn validate_capture_png(png: &[u8], max_width: i64, max_height: i64) -> Result<(i64, i64), String> {
    if !png.starts_with(CAPTURE_PNG_SIGNATURE)
        || !png.ends_with(CAPTURE_PNG_END)
        || max_width <= 0
        || max_height <= 0
    {
        return Err("The capture image is invalid.".into());
    }
    let (header_width, header_height) =
        capture_png_dimensions(png).ok_or_else(|| "The capture image is invalid.".to_string())?;
    let width = i64::from(header_width);
    let height = i64::from(header_height);
    if width > max_width || height > max_height {
        return Err("The capture dimensions are invalid.".into());
    }

    let max_bytes = u64::from(header_width)
        .checked_mul(u64::from(header_height))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| bytes.checked_add(CAPTURE_PNG_SIZE_SLACK))
        .ok_or_else(|| "The capture dimensions are invalid.".to_string())?;
    if u64::try_from(png.len()).unwrap_or(u64::MAX) > max_bytes {
        return Err("The capture image is too large.".into());
    }

    let max_alloc = u64::from(header_width)
        .checked_mul(u64::from(header_height))
        .and_then(|pixels| pixels.checked_mul(CAPTURE_PNG_DECODE_BYTES_PER_PIXEL))
        .and_then(|bytes| bytes.checked_add(CAPTURE_PNG_SIZE_SLACK))
        .ok_or_else(|| "The capture dimensions are invalid.".to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(header_width);
    limits.max_image_height = Some(header_height);
    limits.max_alloc = Some(max_alloc);
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| "The capture image is invalid.".to_string())?;
    if image.width() != header_width || image.height() != header_height {
        return Err("The capture dimensions are invalid.".into());
    }
    Ok((width, height))
}

#[tauri::command]
pub async fn save_file_dialog(
    window: WebviewWindow,
    app: AppHandle,
    default_name: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let editor_id = editor_window_id(&window)?;
    {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&editor_id)
            .ok_or_else(|| "The edited asset could not be found.".to_string())?;
        if asset.kind != CaptureKind::Image {
            return Err("Only image captures can be edited.".into());
        }
    }
    let window_label = window.label().to_string();
    // Localize the filter label from the persisted language preference.
    let language = crate::core::locale::preferred_language(
        &crate::state::load_language(&app),
        &get_locale(),
    );
    let filter_label = crate::core::locale::png_filter_label(language).to_string();
    let dialog_app = app.clone();
    let destination = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_file_name(default_name)
            .add_filter(filter_label, &["png"])
            .blocking_save_file()
            .and_then(|path| path.into_path().ok())
    })
    .await
    .map_err(|error| format!("Could not open the save panel: {error}"))?;

    let state = app.state::<AppState>();
    let mut destinations = state.editor_save_destinations.lock().unwrap();
    let Some(path) = destination else {
        destinations.remove(&window_label);
        return Ok(None);
    };
    let token = uuid::Uuid::new_v4();
    destinations.insert(window_label, ApprovedEditorSave { token, path });
    Ok(Some(token.to_string()))
}

pub(crate) fn restore_focus(app: &AppHandle, session: &CaptureSession) {
    restore_capture_origin(
        app,
        &session.hidden_windows,
        session.was_kiri_frontmost,
        session.return_pid,
    );
}
