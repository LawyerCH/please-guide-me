//! Library, import, recovery and trash commands (main thread).

use super::*;

// ---------------------------------------------------------------------------
// Library commands (main thread)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_assets(
    app: AppHandle,
    query: String,
    showing_trash: bool,
) -> Result<Vec<AssetDto>, String> {
    // Metadata on a custom/external library can block; keep it off the UI thread.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let assets = library.search(&query, showing_trash);
        Ok(assets
            .iter()
            .filter(|asset| showing_trash || (asset.ocr_text.is_none() && asset.qr_text.is_none()))
            .map(|asset| {
                let mut dto = asset_dto(asset);
                dto.file_size = library.asset_file_size(asset);
                dto
            })
            .collect())
    })
    .await
    .map_err(|error| error.to_string())?
}

pub(crate) fn with_asset_mutation(
    app: &AppHandle,
    id: &str,
    mutation: impl FnOnce(&mut crate::core::library::AssetLibrary, &uuid::Uuid) -> Result<(), String>,
) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let library = context.library_mut().map_err(|error| error.to_string())?;
    mutation(library, &parsed)?;
    drop(context);
    emit_library_changed(app);
    Ok(())
}

#[tauri::command]
pub fn set_favorite(app: AppHandle, id: String, favorite: bool) -> Result<(), String> {
    with_asset_mutation(&app, &id, |library, parsed| {
        library
            .set_favorite(favorite, parsed)
            .map_err(|e| e.to_string())
    })
}

#[tauri::command]
pub fn move_to_trash(app: AppHandle, window: WebviewWindow, id: String) -> Result<(), String> {
    with_asset_mutation(&app, &id, |library, parsed| {
        library.move_to_trash(parsed).map_err(|e| e.to_string())
    })?;
    if window.label() != "toast" {
        emit_notice_local(&app, "Moved to Trash".into(), "trash".into());
    }
    Ok(())
}

#[tauri::command]
pub fn restore_asset(app: AppHandle, window: WebviewWindow, id: String) -> Result<(), String> {
    with_asset_mutation(&app, &id, |library, parsed| {
        library.restore(parsed).map_err(|e| e.to_string())
    })?;
    if window.label() != "toast" {
        emit_notice_local(
            &app,
            "Restored to Library".into(),
            "arrow.uturn.backward".into(),
        );
    }
    Ok(())
}

pub(crate) fn complete_library_deletion(
    result: Result<(), LibraryLocationError>,
    notify_committed: impl FnOnce(),
) -> Result<(), String> {
    // Cleanup can fail after the durable index update. Refresh every caller's
    // history in that case, while preserving the cleanup error for the user.
    if result.is_ok()
        || matches!(
            &result,
            Err(LibraryLocationError::Library(
                AssetLibraryError::CleanupFailed { .. }
            ))
        )
    {
        notify_committed();
    }
    result.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn permanently_delete(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || permanently_delete_inner(app, id))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn permanently_delete_inner(app: AppHandle, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let store = app.state::<crate::protocol::ProtocolStore>();
    let result: Result<(), LibraryLocationError> =
        crate::protocol::with_thumbnail_invalidation(&store, parsed, || {
            let mut context = state.library.lock().unwrap();
            context.library_mut()?.permanently_delete(&parsed)?;
            Ok(())
        });
    complete_library_deletion(result, || emit_library_changed(&app))?;
    emit_notice_local(&app, "Deleted Permanently".into(), "trash.fill".into());
    Ok(())
}

#[tauri::command]
pub async fn empty_trash(app: AppHandle) -> Result<(), String> {
    // Thumbnail generation and filesystem cleanup can both wait. Keep those
    // waits off the UI thread so confirmation and native events stay live.
    tauri::async_runtime::spawn_blocking(move || empty_trash_inner(app))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn empty_trash_inner(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let store = app.state::<crate::protocol::ProtocolStore>();
    let result: Result<(), LibraryLocationError> =
        crate::protocol::with_selected_thumbnail_invalidations(&store, || {
            let mut context = state.library.lock().unwrap();
            let mut removed_ids = Vec::new();
            let result = (|| {
                let library = context.library_mut()?;
                removed_ids = library
                    .all_assets(true)
                    .into_iter()
                    .map(|asset| asset.id)
                    .collect();
                library.empty_trash()?;
                Ok(())
            })();
            (removed_ids, result)
        });
    complete_library_deletion(result, || emit_library_changed(&app))?;
    emit_notice_local(&app, "Trash Emptied".into(), "trash.slash".into());
    Ok(())
}

/// Parses a batch of asset ids (frontend sends a JSON array of uuids).
pub(crate) fn parse_ids(ids: &[String]) -> Result<Vec<uuid::Uuid>, String> {
    ids.iter()
        .map(|id| uuid::Uuid::parse_str(id).map_err(|e| e.to_string()))
        .collect()
}

#[tauri::command]
pub fn batch_move_to_trash(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    let parsed = parse_ids(&ids)?;
    {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        context
            .library_mut()
            .map_err(|error| error.to_string())?
            .batch_move_to_trash(&parsed)
            .map_err(|e| e.to_string())?;
    }
    emit_library_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn batch_restore(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    let parsed = parse_ids(&ids)?;
    {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        context
            .library_mut()
            .map_err(|error| error.to_string())?
            .batch_restore(&parsed)
            .map_err(|e| e.to_string())?;
    }
    emit_library_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn batch_permanently_delete(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || batch_permanently_delete_inner(app, ids))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn batch_permanently_delete_inner(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    let parsed = parse_ids(&ids)?;
    let state = app.state::<AppState>();
    let store = app.state::<crate::protocol::ProtocolStore>();
    let result: Result<(), LibraryLocationError> =
        crate::protocol::with_thumbnail_invalidations(&store, &parsed, || {
            let mut context = state.library.lock().unwrap();
            context.library_mut()?.batch_permanently_delete(&parsed)?;
            Ok(())
        });
    complete_library_deletion(result, || emit_library_changed(&app))
}

#[tauri::command]
pub fn batch_set_favorite(app: AppHandle, ids: Vec<String>, favorite: bool) -> Result<(), String> {
    let parsed = parse_ids(&ids)?;
    {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        context
            .library_mut()
            .map_err(|error| error.to_string())?
            .batch_set_favorite(favorite, &parsed)
            .map_err(|e| e.to_string())?;
    }
    emit_library_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn copy_asset(app: AppHandle, window: WebviewWindow, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let (asset, path) = {
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .cloned()
            .ok_or_else(|| "The capture could not be found.".to_string())?;
        let path = library
            .readable_asset_url(&asset)
            .map_err(|error| error.to_string())?;
        (asset, path)
    };
    match asset.kind {
        CaptureKind::Image => {
            let data = std::fs::read(&path).map_err(|e| e.to_string())?;
            platform::write_image_to_clipboard(&data).map_err(|e| e.to_string())?;
        }
        CaptureKind::Video | CaptureKind::Gif => {
            platform::write_file_to_clipboard(&path).map_err(|e| e.to_string())?;
        }
    }
    drop(context);
    if window.label() != "toast" {
        emit_notice_local(
            &app,
            "Copied to Clipboard".into(),
            "checkmark.circle.fill".into(),
        );
    }
    Ok(())
}

/// Copy the saved file rather than its image pixels, for file-manager paste.
#[tauri::command]
pub fn copy_asset_file(app: AppHandle, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let path = {
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library.asset_by_id(&parsed)
            .ok_or_else(|| "The capture could not be found.".to_string())?;
        library.readable_asset_url(asset).map_err(|error| error.to_string())?
    };
    platform::write_file_to_clipboard(&path).map_err(|error| error.to_string())?;
    drop(context);
    emit_notice_local(&app, "Copied to Clipboard".into(), "checkmark.circle.fill".into());
    Ok(())
}

#[tauri::command]
pub fn open_asset(app: AppHandle, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let asset = context
        .library()
        .map_err(|error| error.to_string())?
        .asset_by_id(&parsed)
        .cloned()
        .ok_or_else(|| "The capture could not be found.".to_string())?;
    let (width, height) = (asset.pixel_width, asset.pixel_height);
    drop(context);

    // In-app viewer window (image preview / video player), Esc to close.
    let label = format!("viewer-{}", asset.id.to_string().to_lowercase());
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    // Size the window to the asset's aspect ratio (clamped), so an image
    // opens close to its natural shape without covering the screen.
    let aspect = if width > 0 && height > 0 {
        (width as f64 / height as f64).clamp(0.4, 2.6)
    } else {
        1.5
    };
    let win_h = 640.0f64;
    let win_w = (win_h * aspect).clamp(360.0, 1200.0);
    let asset_id = asset.id;
    let window_title = format!(
        "{} — please-guide-me",
        asset.title.as_deref().unwrap_or(&asset.filename)
    );
    std::thread::Builder::new()
        .name("kiri-open-viewer".into())
        .spawn(move || {
            // Windows WebView2 window creation dispatches through the main
            // event loop. Building it inside this synchronous IPC command
            // leaves the new native window white while the command owns that
            // same loop. Create it from a worker after the IPC can return.
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.show();
                let _ = window.set_focus();
                return;
            }
            match WebviewWindowBuilder::new(
                &app,
                label,
                WebviewUrl::App(format!("index.html?window=viewer&id={asset_id}").into()),
            )
            .title(window_title)
            .inner_size(win_w, win_h)
            .resizable(true)
            .shadow(true)
            .decorations(true)
            .build()
            {
                Ok(_) => log::info!("[viewer] window opened asset_id={asset_id}"),
                Err(error) => {
                    log::error!("[viewer] window creation failed asset_id={asset_id}: {error}")
                }
            }
        })
        .map_err(|error| format!("The preview could not be opened: {error}"))?;
    Ok(())
}

pub(crate) fn restore_editor_window(window: &WebviewWindow) -> Result<(), String> {
    window.show().and_then(|_| window.unminimize()).and_then(|_| window.set_focus())
        .map_err(|error| format!("The screenshot window could not be restored: {error}"))
}

pub(crate) fn restore_pinned_window(window: &WebviewWindow) -> Result<(), String> {
    window.set_always_on_top(true)
        .map_err(|error| format!("The screenshot could not be pinned: {error}"))?;
    // Tell a reused WebView to reflect its restored native pin state.
    let _ = window.emit_to(window.label(), "pin-on-top", ());
    restore_editor_window(window)
}

#[tauri::command]
pub async fn pin_asset(window: WebviewWindow, app: AppHandle, id: String) -> Result<(), String> {
    if !matches!(window.label(), "library" | "toast") {
        return Err("Only the library or completion preview can pin a screenshot.".into());
    }
    open_pinned_screenshot(app, id).await
}

pub(crate) async fn open_pinned_screenshot(app: AppHandle, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|_| "Invalid screenshot.".to_string())?;
    let asset = {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library.asset_by_id(&parsed).cloned()
            .ok_or_else(|| "Screenshot not found.".to_string())?;
        if asset.kind != CaptureKind::Image || asset.ocr_text.is_some() || asset.trashed_at.is_some() {
            return Err("Only active screenshots can be pinned.".into());
        }
        library.readable_asset_url(&asset).map_err(|error| error.to_string())?;
        asset
    };
    let label = format!("pin-{}", asset.id.to_string().to_lowercase());
    if let Some(window) = app.get_webview_window(&label) {
        restore_pinned_window(&window)?;
        return Ok(());
    }
    let pixel_size = (asset.pixel_width, asset.pixel_height);
    let origin = {
        let state = app.state::<AppState>();
        let placements = state.capture_pin_placements.lock().unwrap();
        placements.get(asset.id, pixel_size)
    };
    // A native monitor query may dispatch to the event loop. Never retain
    // the origin mutex while waiting on that loop's capture confirmations.
    let monitors = app.available_monitors().unwrap_or_default();
    let placement = origin.filter(|origin| monitors.iter().any(|monitor| {
            origin.fits_monitor(Rect::new(f64::from(monitor.position().x), f64::from(monitor.position().y),
                f64::from(monitor.size().width), f64::from(monitor.size().height)), monitor.scale_factor())
        })).or_else(|| {
            // Old/imported images have no source selection. Open a readable
            // reference within the current display's usable area instead of
            // shrinking a long screenshot to its full-height thumbnail.
            let monitor = app.cursor_position().ok()
                .and_then(|point| app.monitor_from_point(point.x, point.y).ok().flatten())
                .or_else(|| app.primary_monitor().ok().flatten())?;
            let backing_scale = monitor.scale_factor();
            let area = monitor.work_area();
            let work_area = Rect::new(f64::from(area.position.x) / backing_scale,
                f64::from(area.position.y) / backing_scale,
                f64::from(area.size.width) / backing_scale,
                f64::from(area.size.height) / backing_scale);
            Some(crate::core::pin_placement::CapturePinPlacement {
                frame: crate::core::pin_placement::fitted_reference_frame(pixel_size, backing_scale, work_area),
                backing_scale,
                pixel_size,
            })
        });
    let fallback = crate::core::pin_placement::fitted_reference_frame(pixel_size, 1.0, Rect::new(0.0, 0.0, 680.0, 480.0));
    let (width, height) = placement.map(|origin| (origin.frame.width, origin.frame.height))
        .unwrap_or((fallback.width, fallback.height));
    let asset_id = asset.id;
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(window) = app.get_webview_window(&label) {
            restore_pinned_window(&window)?; return Ok(());
        }
        let builder = WebviewWindowBuilder::new(&app, label,
            WebviewUrl::App(format!("index.html?window=pin&id={asset_id}").into()))
            .title("Pinned Screenshot — please-guide-me")
            .inner_size(width, height)
            .min_inner_size(80.0, 60.0)
            // GTK needs resizable windows for both native and programmatic
            // sizing; Linux installs fixed-aspect geometry hints before mapping.
            // Other platforms keep native edges from bypassing the web grip.
            .resizable(cfg!(target_os = "linux"))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .visible(false);
        let builder = if let Some(origin) = placement {
            builder.position(origin.frame.x, origin.frame.y)
        } else { builder };
        let window = builder.build()
            .map_err(|error| format!("Pinned screenshot could not be opened: {error}"))?;
        if let Some(origin) = placement {
            // Windows requires physical coordinates after creation to avoid
            // Tao choosing a different monitor's DPI for logical positions.
            if let Err(error) = platform::place_transient_window(&window, origin.frame, origin.backing_scale) {
                let _ = window.close();
                return Err(format!("Pinned screenshot could not be positioned: {error}"));
            }
        }
        #[cfg(target_os = "linux")]
        if let Err(error) = platform::linux::show_pinned_screenshot(&window, width, height) {
            let _ = window.close();
            return Err(format!("Pinned screenshot could not be opened: {error:#}"));
        }
        #[cfg(not(target_os = "linux"))]
        if let Err(error) = window.show().and_then(|_| window.set_focus()) {
            let _ = window.close();
            return Err(format!("Pinned screenshot could not be shown: {error}"));
        }
        log::info!("[pin] screenshot opened asset_id={asset_id}");
        Ok(())
    }).await.map_err(|error| format!("Pinned screenshot window stopped: {error}"))?
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EditorCopyIntent {
    Completion,
    Deferred,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorOpenRequest {
    recognize_qr: bool,
    copy_intent: Option<EditorCopyIntent>,
}

#[tauri::command]
pub async fn open_editor(
    app: AppHandle,
    id: String,
    recognize_qr: Option<bool>,
    copy_intent: Option<EditorCopyIntent>,
) -> Result<(), String> {
    // Secondary WebViews must be built off the synchronous IPC handler on
    // Windows. Await creation so a failed open leaves the completion card usable.
    tauri::async_runtime::spawn_blocking(move || {
        open_editor_inner(app, id, recognize_qr.unwrap_or(false), copy_intent)
    }).await.map_err(|error| format!("The screenshot editor could not be opened: {error}"))?
}

pub(crate) fn open_editor_inner(
    app: AppHandle,
    id: String,
    recognize_qr: bool,
    copy_intent: Option<EditorCopyIntent>,
) -> Result<(), String> {
    let parsed =
        uuid::Uuid::parse_str(&id).map_err(|_| "The capture id is invalid.".to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let asset = context
        .library()
        .map_err(|error| error.to_string())?
        .asset_by_id(&parsed)
        .cloned()
        .ok_or_else(|| "The capture could not be found.".to_string())?;
    if asset.kind != CaptureKind::Image {
        return Err("Only image captures can be edited.".into());
    }
    drop(context);

    let label = format!("editor-{}", asset.id.to_string().to_lowercase());
    let copy_intent = copy_intent.filter(|_| asset.ocr_text.is_none());
    let reuse = |window: WebviewWindow| {
        restore_editor_window(&window)?;
        if recognize_qr || copy_intent.is_some() {
            // Merge both actions while the WebView is loading. Never navigate
            // an existing editor and lose its draft or undo history.
            let mut requests = state.editor_open_requests.lock().unwrap();
            let pending = requests.entry(window.label().to_string()).or_default();
            pending.recognize_qr |= recognize_qr;
            pending.copy_intent = copy_intent.or(pending.copy_intent);
            drop(requests);
            window.emit_to(window.label(), "editor-open-request", ())
                .map_err(|_| if recognize_qr { "QR recognition failed." } else { EDITOR_OPEN_FAILED }.to_string())?;
        }
        Ok(())
    };
    if let Some(window) = app.get_webview_window(&label) {
        return reuse(window);
    }
    let asset_id = asset.id;
    let qr_query = if recognize_qr { "&qr=1" } else { "" };
    let mode = if asset.ocr_text.is_some() {
        "&readonly=1"
    } else {
        match copy_intent {
            Some(EditorCopyIntent::Completion) => "&copy=completion",
            Some(EditorCopyIntent::Deferred) => "&copy=deferred",
            None => "",
        }
    };
    match WebviewWindowBuilder::new(
        &app,
        &label,
        WebviewUrl::App(format!("index.html?window=editor&id={asset_id}{qr_query}{mode}").into()),
    )
    .title("kiri")
    .inner_size(880.0, 620.0)
    .min_inner_size(520.0, 420.0)
    .resizable(true)
    .shadow(true)
    .decorations(true)
    .build()
    {
        Ok(_) => {
            log::info!("[editor] window opened asset_id={asset_id}");
            Ok(())
        }
        Err(error) => {
            // Another opener can win after our reuse check. Retain its draft.
            if let Some(window) = app.get_webview_window(&label) {
                return reuse(window);
            }
            log::error!("[editor] window creation failed asset_id={asset_id}: {error}");
            Err("The screenshot editor could not be opened.".into())
        }
    }
}

#[tauri::command]
pub fn take_editor_open_request(window: WebviewWindow, app: AppHandle) -> Result<Option<EditorOpenRequest>, String> {
    editor_window_id(&window)?;
    let state = app.state::<AppState>();
    let requested = state.editor_open_requests.lock().unwrap().remove(window.label());
    Ok(requested)
}

#[tauri::command]
pub fn get_asset(app: AppHandle, id: String) -> Result<AssetDto, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let library = context.library().map_err(|error| error.to_string())?;
    let asset = library
        .asset_by_id(&parsed)
        .cloned()
        .ok_or_else(|| "The capture could not be found.".to_string())?;
    Ok(asset_dto(&asset))
}

#[tauri::command]
pub async fn reveal_asset(app: AppHandle, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let path = {
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .cloned()
            .ok_or_else(|| "The capture could not be found.".to_string())?;
        library
            .readable_asset_url(&asset)
            .map_err(|error| error.to_string())?
    };
    reveal_path_async(path).await
}

pub(crate) async fn reveal_path_async(path: PathBuf) -> Result<(), String> {
    #[cfg(windows)]
    { tauri::async_runtime::spawn_blocking(move || platform::reveal_path(&path).map_err(|error| error.to_string()))
        .await.map_err(|error| error.to_string())? }
    #[cfg(not(windows))]
    { platform::reveal_path(&path).map_err(|error| error.to_string()) }
}

#[tauri::command]
pub fn get_library_status(app: AppHandle) -> LibraryStatusDto {
    let state = app.state::<AppState>();
    let status = state.library.lock().unwrap().status();
    status.into()
}

#[tauri::command]
pub fn get_asset_availability(app: AppHandle, id: String) -> Result<AssetAvailabilityDto, String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    let status = match context.library() {
        Ok(library) => match library
            .asset_availability(&parsed)
            .map_err(|error| error.to_string())?
        {
            crate::core::library::AssetAvailability::Ready => "ready",
            crate::core::library::AssetAvailability::Missing => "missing",
            crate::core::library::AssetAvailability::Unreadable => "unreadable",
        },
        Err(LibraryLocationError::Unavailable | LibraryLocationError::Migrating) => {
            "libraryUnavailable"
        }
        Err(error) => return Err(error.to_string()),
    };
    Ok(AssetAvailabilityDto { status })
}

#[tauri::command]
pub async fn reveal_library(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let root = {
        let mut context = state.library.lock().unwrap();
        context.library().map_err(|error| error.to_string())?;
        context.root().to_path_buf()
    };
    reveal_path_async(root).await
}

#[tauri::command]
pub fn retry_library(app: AppHandle) -> Result<LibraryStatusDto, String> {
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    context.retry().map_err(|error| error.to_string())?;
    let status = context.status().into();
    drop(context);
    crate::protocol::clear_thumbnails(&app.state::<crate::protocol::ProtocolStore>());
    emit_library_changed(&app);
    Ok(status)
}

pub(crate) async fn pick_library_folder(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok())
    })
    .await
    .map_err(|error| format!("Could not open the folder picker: {error}"))
}

pub(crate) fn ensure_library_location_change_idle(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if state.capture.lock().unwrap().session.is_some() || state.scroll_capture.is_active() {
        return Err("Finish the current capture before moving the library.".into());
    }
    let recording = state.recording.lock().unwrap();
    if recording.is_starting
        || recording.is_recording
        || recording.is_paused
        || recording.is_transitioning
        || recording.is_finalizing
    {
        return Err("Finish the current recording before moving the library.".into());
    }
    Ok(())
}

pub(crate) async fn migrate_active_library(
    app: &AppHandle,
    target_root: PathBuf,
    replace_same_library: bool,
) -> Result<LibraryStatusDto, String> {
    let state = app.state::<AppState>();
    let transition = state.library_transition.lock().unwrap();
    ensure_library_location_change_idle(app)?;
    let source = {
        let mut context = state.library.lock().unwrap();
        if context.root_matches(&target_root) {
            context.retry().map_err(|error| error.to_string())?;
            return Ok(context.status().into());
        }
        context
            .begin_migration()
            .map_err(|error| error.to_string())?
    };
    drop(transition);
    emit_library_changed(app);
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        library_location::migrate_library(&source, &target_root, replace_same_library)
    })
    .await;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    match prepared {
        Ok(Ok(prepared)) => {
            let activation = context
                .activate_prepared(prepared)
                .map_err(|error| error.to_string());
            let status = activation.map(|()| context.status().into());
            drop(context);
            if status.is_ok() {
                crate::protocol::clear_thumbnails(&app.state::<crate::protocol::ProtocolStore>());
            }
            // Activation can restore the source after a configuration write
            // failure. Every subscriber must leave the earlier Moving state.
            emit_library_changed(app);
            status
        }
        Ok(Err(error)) => {
            context.cancel_migration();
            drop(context);
            emit_library_changed(app);
            Err(error.to_string())
        }
        Err(error) => {
            context.cancel_migration();
            drop(context);
            emit_library_changed(app);
            Err(format!("The library move did not finish: {error}"))
        }
    }
}

#[tauri::command]
pub async fn choose_library_location(app: AppHandle) -> Result<LibraryStatusDto, String> {
    let Some(container) = pick_library_folder(&app).await? else {
        return Ok(get_library_status(app));
    };
    let target = library_location::target_root_for_container(&container)
        .map_err(|error| error.to_string())?;
    if target.exists() {
        let availability = {
            let state = app.state::<AppState>();
            let availability = state.library.lock().unwrap().status().availability;
            availability
        };
        match availability {
            LibraryAvailability::Ready => migrate_active_library(&app, target, true).await,
            LibraryAvailability::Unavailable => switch_to_existing_library(&app, target).await,
            LibraryAvailability::Migrating => Err("library storage is being moved".into()),
        }
    } else {
        migrate_active_library(&app, target, false).await
    }
}

#[tauri::command]
pub async fn restore_default_library(app: AppHandle) -> Result<LibraryStatusDto, String> {
    let (target, availability) = {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        if context.is_default() {
            context.retry().map_err(|error| error.to_string())?;
            return Ok(context.status().into());
        }
        (
            context.default_root().to_path_buf(),
            context.status().availability,
        )
    };
    match availability {
        LibraryAvailability::Ready => migrate_active_library(&app, target, true).await,
        LibraryAvailability::Unavailable => {
            Err("Reconnect the library before restoring the default location.".into())
        }
        LibraryAvailability::Migrating => Err("library storage is being moved".into()),
    }
}

#[tauri::command]
pub async fn locate_library(app: AppHandle) -> Result<LibraryStatusDto, String> {
    let Some(selected) = pick_library_folder(&app).await? else {
        return Ok(get_library_status(app));
    };
    switch_to_existing_library(&app, selected).await
}

pub(crate) async fn switch_to_existing_library(
    app: &AppHandle,
    selected: PathBuf,
) -> Result<LibraryStatusDto, String> {
    let state = app.state::<AppState>();
    let transition = state.library_transition.lock().unwrap();
    ensure_library_location_change_idle(app)?;
    let (expected_id, expected_generation, expected_root) = {
        let mut context = state.library.lock().unwrap();
        if context.status().availability != LibraryAvailability::Unavailable {
            return Err("Locate is available only while the library is unavailable.".into());
        }
        if context.root_matches(&selected) {
            context.retry().map_err(|error| error.to_string())?;
            return Ok(context.status().into());
        }
        context
            .begin_locating()
            .map_err(|error| error.to_string())?;
        (
            context.expected_library_id(),
            context.expected_library_generation(),
            context.root().to_path_buf(),
        )
    };
    drop(transition);
    emit_library_changed(app);
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        library_location::prepare_existing_location(
            &selected,
            expected_id,
            expected_generation,
            &expected_root,
        )
    })
    .await;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    match prepared {
        Ok(Ok(prepared)) => {
            let activation = context
                .activate_prepared(prepared)
                .map_err(|error| error.to_string());
            let status = activation.map(|()| context.status().into());
            drop(context);
            if status.is_ok() {
                crate::protocol::clear_thumbnails(&app.state::<crate::protocol::ProtocolStore>());
            }
            emit_library_changed(app);
            status
        }
        Ok(Err(error)) => {
            context.cancel_locating();
            drop(context);
            emit_library_changed(app);
            Err(error.to_string())
        }
        Err(error) => {
            context.cancel_locating();
            drop(context);
            emit_library_changed(app);
            Err(format!(
                "The selected library could not be checked: {error}"
            ))
        }
    }
}

#[tauri::command]
pub async fn restore_missing_asset(app: AppHandle, id: String) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let (filter_label, extension, expected_asset) = {
        let state = app.state::<AppState>();
        let mut context = state.library.lock().unwrap();
        let library = context.library().map_err(|error| error.to_string())?;
        let asset = library
            .asset_by_id(&parsed)
            .cloned()
            .ok_or_else(|| "The capture could not be found.".to_string())?;
        if library
            .asset_availability(&parsed)
            .map_err(|error| error.to_string())?
            != crate::core::library::AssetAvailability::Missing
        {
            return Err("The capture file is not missing.".into());
        }
        let extension = crate::core::library::replacement_file_extension(&asset)
            .map_err(|error| error.to_string())?;
        let label = match asset.kind {
            CaptureKind::Image => "PNG image",
            CaptureKind::Video if extension == "mov" => "MOV video",
            CaptureKind::Video => "MP4 video",
            CaptureKind::Gif => "GIF image",
        };
        (label, extension, asset)
    };
    let dialog_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .add_filter(filter_label, &[extension])
            .blocking_pick_file()
            .and_then(|path| path.into_path().ok())
    })
    .await
    .map_err(|error| format!("Could not open the file picker: {error}"))?;
    let Some(selected) = selected else {
        return Ok(false);
    };
    let validation_path = selected.clone();
    let validation_asset = expected_asset.clone();
    let proof = tauri::async_runtime::spawn_blocking(move || {
        let proof =
            crate::core::library::replacement_file_proof(&validation_path, &validation_asset)
                .map_err(|error| error.to_string())?;
        validate_replacement_metadata(&validation_asset, &validation_path)?;
        Ok::<_, String>(proof)
    })
    .await
    .map_err(|error| format!("Could not validate the selected file: {error}"))??;
    let state = app.state::<AppState>();
    let mut context = state.library.lock().unwrap();
    context
        .library_mut()
        .map_err(|error| error.to_string())?
        .restore_missing_asset(&parsed, &selected, &proof)
        .map_err(|error| error.to_string())?;
    drop(context);
    crate::protocol::clear_thumbnail(&app.state::<crate::protocol::ProtocolStore>(), parsed);
    emit_asset_content_changed(&app, &parsed);
    emit_library_changed(&app);
    Ok(true)
}

pub(crate) fn validate_replacement_metadata(asset: &CaptureAsset, path: &Path) -> Result<(), String> {
    let (pixel_width, pixel_height, duration) = match asset.kind {
        CaptureKind::Image => {
            let reader = image::ImageReader::open(path)
                .map_err(|_| "The selected PNG could not be read.".to_string())?
                .with_guessed_format()
                .map_err(|_| "The selected PNG could not be read.".to_string())?;
            if reader.format() != Some(image::ImageFormat::Png) {
                return Err("The selected file is not a PNG image.".into());
            }
            let decoded = reader
                .decode()
                .map_err(|_| "The selected PNG is invalid.".to_string())?;
            (
                i64::from(decoded.width()),
                i64::from(decoded.height()),
                None,
            )
        }
        #[cfg(windows)]
        CaptureKind::Video => {
            let (width, height) = crate::gif::video_dimensions(path)
                .map_err(|_| "The selected video file is invalid.".to_string())?;
            (i64::from(width), i64::from(height), asset.duration)
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        CaptureKind::Gif => {
            let reader = image::ImageReader::open(path)
                .map_err(|_| "The selected GIF could not be read.".to_string())?
                .with_guessed_format()
                .map_err(|_| "The selected GIF could not be read.".to_string())?;
            if reader.format() != Some(image::ImageFormat::Gif) {
                return Err("The selected file is not a GIF image.".into());
            }
            let decoded = reader
                .decode()
                .map_err(|_| "The selected GIF is invalid.".to_string())?;
            (
                i64::from(decoded.width()),
                i64::from(decoded.height()),
                asset.duration,
            )
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        CaptureKind::Video => crate::record::probe_video_native(path)
            .ok_or_else(|| "The selected media file is invalid.".to_string())?,
    };
    if (asset.pixel_width > 0 && pixel_width != asset.pixel_width)
        || (asset.pixel_height > 0 && pixel_height != asset.pixel_height)
        || asset
            .duration
            .is_some_and(|expected| duration.is_none_or(|actual| (actual - expected).abs() > 0.25))
    {
        return Err("The selected file does not match this library item.".into());
    }
    Ok(())
}

#[tauri::command]
pub fn remove_missing_asset(app: AppHandle, id: String) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let state = app.state::<AppState>();
    let store = app.state::<crate::protocol::ProtocolStore>();
    let result = crate::protocol::with_thumbnail_invalidation(&store, parsed, || {
        let mut context = state.library.lock().unwrap();
        context.library_mut()?.remove_missing_asset(&parsed)?;
        Ok(())
    });
    complete_library_deletion(result, || emit_library_changed(&app))
}

#[tauri::command]
pub async fn list_pending_recordings(app: AppHandle) -> Result<Vec<PendingRecordingDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let Ok(_transition) = state.recording_recovery_transition.try_lock() else {
            return Ok(Vec::new());
        };
        let pending = state.recording_recovery.lock().unwrap().list();
        Ok(pending
            .into_iter()
            .map(|pending| PendingRecordingDto {
                id: pending.id.to_string(),
                created_at: pending.created_at,
            })
            .collect())
    })
    .await
    .map_err(|error| format!("Could not check pending recordings: {error}"))?
}

#[tauri::command]
pub fn get_recording_save_jobs(app: AppHandle) -> Vec<RecordingSaveJobDto> {
    app.state::<AppState>().recording_save_jobs.lock().unwrap().snapshot()
}

#[tauri::command]
pub async fn retry_pending_recordings(app: AppHandle) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || retry_pending_recordings_inner(&app))
        .await
        .map_err(|error| format!("Could not retry pending recordings: {error}"))?
}

pub(crate) fn retry_pending_recordings_inner(app: &AppHandle) -> Result<usize, String> {
    let state = app.state::<AppState>();
    let _transition = state
        .recording_recovery_transition
        .try_lock()
        .map_err(|_| "A recording is still being saved.".to_string())?;
    let pending_items = state.recording_recovery.lock().unwrap().list();
    if pending_items.is_empty() {
        return Ok(0);
    }

    let mut imported_count = 0;
    let mut completed_count = 0;
    let mut first_error = None;
    for mut pending in pending_items {
        let result = (|| -> Result<bool, String> {
            let video_path = state
                .recording_recovery
                .lock()
                .unwrap()
                .validate_video(&pending)
                .map_err(|error| error.to_string())?;
            let asset_state = {
                let store = state.recording_recovery.lock().unwrap();
                recovery_asset_state(&state, &store, &pending)?
            };
            match asset_state {
                RecoveryAssetState::Matching => {
                    cleanup_verified_recovery(&state, &mut pending)?;
                    return Ok(false);
                }
                RecoveryAssetState::Conflict => {
                    return Err(
                        "The active library contains a different item with this recording id."
                            .into(),
                    )
                }
                RecoveryAssetState::Absent | RecoveryAssetState::RestorableVideo => {}
            }

            state
                .recording_recovery
                .lock()
                .unwrap()
                .prepare_import(&mut pending, CaptureKind::Video, &video_path)
                .map_err(|error| error.to_string())?;
            #[cfg(windows)]
            let (pixel_width, pixel_height, duration) = {
                let (width, height) =
                    crate::gif::video_dimensions(&video_path).map_err(|error| error.to_string())?;
                (i64::from(width), i64::from(height), pending.duration)
            };
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let (pixel_width, pixel_height, duration) =
                crate::record::probe_video_native(&video_path)
                    .ok_or_else(|| "The pending recording is not a valid MP4.".to_string())?;
            import_recovery_output(
                &state,
                &video_path,
                &pending,
                CaptureKind::Video,
                "mp4",
                pixel_width,
                pixel_height,
                duration.or(pending.duration),
            )?;
            cleanup_verified_recovery(&state, &mut pending)?;
            Ok(true)
        })();

        match result {
            Ok(imported) => {
                completed_count += 1;
                imported_count += usize::from(imported);
            }
            Err(error) => {
                log::error!("recording recovery {} failed: {error}", pending.id);
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    if imported_count > 0 {
        emit_library_changed(app);
    }
    if completed_count == 0 {
        return Err(first_error.unwrap_or_else(|| "No recording could be recovered.".into()));
    }
    Ok(imported_count)
}

pub(crate) fn cleanup_verified_recovery(
    state: &AppState,
    pending: &mut PendingRecording,
) -> Result<(), String> {
    let store = state.recording_recovery.lock().unwrap();
    let mut context = state.library.lock().unwrap();
    let library = context.library().map_err(|error| error.to_string())?;
    store
        .finish_verified_import(library, pending)
        .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryAssetState {
    Absent,
    RestorableVideo,
    Matching,
    Conflict,
}

pub(crate) fn recovery_asset_state(
    state: &AppState,
    store: &crate::core::recording_recovery::RecordingRecoveryStore,
    pending: &PendingRecording,
) -> Result<RecoveryAssetState, String> {
    let mut context = state.library.lock().unwrap();
    let library = context.library().map_err(|error| error.to_string())?;
    let Some(asset) = library.asset_by_id(&pending.id) else {
        return Ok(RecoveryAssetState::Absent);
    };
    match library
        .asset_availability(&asset.id)
        .map_err(|error| error.to_string())?
    {
        crate::core::library::AssetAvailability::Ready => {
            let path = library
                .readable_asset_url(asset)
                .map_err(|error| error.to_string())?;
            if store
                .imported_asset_matches(pending, asset, &path)
                .map_err(|error| error.to_string())?
            {
                Ok(RecoveryAssetState::Matching)
            } else {
                Ok(RecoveryAssetState::Conflict)
            }
        }
        crate::core::library::AssetAvailability::Missing
            if asset.kind == CaptureKind::Video
                && store
                    .recovery_matches_import_proof(pending)
                    .map_err(|error| error.to_string())? =>
        {
            Ok(RecoveryAssetState::RestorableVideo)
        }
        crate::core::library::AssetAvailability::Missing
        | crate::core::library::AssetAvailability::Unreadable => Ok(RecoveryAssetState::Conflict),
    }
}
