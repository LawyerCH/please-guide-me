//! Support, settings, locale, shortcut, authorization and quit commands.

use super::*;

// ---------------------------------------------------------------------------
// Settings / locale / shortcuts
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn log_frontend_error(window: WebviewWindow, message: String) -> Result<(), String> {
    require_known_frontend_window(&window)?;
    log::error!("[frontend] {}", sanitize_frontend_log(message));
    Ok(())
}

pub(crate) fn require_known_frontend_window(window: &WebviewWindow) -> Result<(), String> {
    let label = window.label();
    if matches!(
        label,
        "library" | "overlay" | "countdown" | "control-panel" | "recording-region" | "ripple" | "confirm" | "toast"
            | "keys" | "recording-ink"
    ) || ["viewer-", "editor-"]
        .iter()
        .any(|prefix| label.starts_with(prefix))
    {
        Ok(())
    } else {
        Err("This command is unavailable from this window.".into())
    }
}

pub(crate) fn sanitize_frontend_log(message: String) -> String {
    const MAX_BYTES: usize = 4 * 1024;
    let mut sanitized = String::with_capacity(message.len().min(MAX_BYTES));
    for character in message.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        if sanitized.len() + character.len_utf8() > MAX_BYTES {
            break;
        }
        sanitized.push(character);
    }
    sanitized
}

#[tauri::command]
pub async fn show_confirm_dialog(
    app: AppHandle,
    kind: String,
    title: String,
    message: String,
    confirmLabel: String,
    ids: Option<Vec<String>>,
    localize: Option<bool>,
) -> Result<(), String> {
    let handle = app.clone();
    let task = move || {
        crate::state::show_confirm_dialog(
            &handle,
            kind,
            title,
            message,
            confirmLabel,
            ids.unwrap_or_default(),
            localize.unwrap_or(false),
        )
    };
    #[cfg(windows)]
    {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        crate::window_tasks::dispatch(move || {
            let _ = sender.send(task());
        })?;
        receiver
            .await
            .map_err(|_| "The confirmation window task stopped.".to_string())?
    }
    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(move || linux_run_on_main(&app, task))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(task)
            .await
            .map_err(|error| error.to_string())?
    }
}

#[tauri::command]
pub fn mic_supported() -> bool {
    platform::mic_supported()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilitiesDto {
    pub scrolling_capture: bool,
    pub recording: bool,
    pub local_ocr: bool,
    pub system_audio: bool,
    pub microphone: bool,
    pub click_highlights: bool,
    pub keystroke_display: bool,
    pub video_editing: bool,
    pub video_speed_editing: bool,
    pub video_effects_editing: bool,
    pub video_annotations_editing: bool,
    pub video_export_presets: bool,
    pub manual_updates: bool,
}

#[tauri::command]
pub fn platform_capabilities() -> PlatformCapabilitiesDto {
    PlatformCapabilitiesDto {
        scrolling_capture: crate::scroll_capture::supported(),
        video_editing: crate::video_export::editing_available(),
        video_speed_editing: cfg!(any(windows, target_os = "macos")),
        video_effects_editing: cfg!(any(windows, target_os = "macos")),
        video_annotations_editing: cfg!(any(windows, target_os = "macos")),
        video_export_presets: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        manual_updates: cfg!(target_os = "linux"),
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        recording: true,
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        recording: false,
        local_ocr: true,
        #[cfg(any(windows, target_os = "macos"))]
        system_audio: true,
        #[cfg(target_os = "linux")]
        system_audio: crate::linux_audio::supported(),
        microphone: platform::mic_supported(),
        #[cfg(any(windows, target_os = "macos"))]
        click_highlights: true,
        #[cfg(not(any(windows, target_os = "macos")))]
        click_highlights: false,
        #[cfg(any(windows, target_os = "macos"))]
        keystroke_display: true,
        #[cfg(not(any(windows, target_os = "macos")))]
        keystroke_display: false,
    }
}

#[tauri::command]
pub fn get_language(app: AppHandle) -> String {
    crate::state::load_language(&app)
}

#[tauri::command]
pub fn set_language(app: AppHandle, language: String) -> Result<(), String> {
    if !crate::core::locale::is_language(&language) {
        return Err("Invalid language.".into());
    }
    crate::state::save_language(&app, &language)
        .map_err(|_| "Could not save the language preference.".to_string())?;
    app.emit("language-changed", &language)
        .map_err(|error| error.to_string())?;
    crate::refresh_tray_menu(&app, &language)
}

#[cfg(target_os = "linux")]
pub(crate) fn interface_language(app: &AppHandle) -> String {
    let selected = crate::state::load_language(app);
    if selected.is_empty() { get_locale() } else { selected }
}

#[tauri::command]
pub fn get_locale() -> String {
    crate::core::locale::language_for_locale(&sys_locale::get_locale().unwrap_or_else(|| "en".into()))
        .into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatusDto {
    pub label: String,
    pub status: ShortcutRegistrationStatus,
}

pub(crate) fn shortcut_status(
    binding: Option<tauri_plugin_global_shortcut::Shortcut>,
    registered: bool,
) -> ShortcutStatusDto {
    if crate::shortcut_settings::system_managed() {
        return ShortcutStatusDto {
            label: "kiri --capture".into(),
            status: ShortcutRegistrationStatus::SystemManaged,
        };
    }
    ShortcutStatusDto {
        label: binding
            .map(crate::shortcut_settings::label)
            .unwrap_or_default(),
        status: if binding.is_none() {
            ShortcutRegistrationStatus::Disabled
        } else if registered {
            ShortcutRegistrationStatus::Enabled
        } else {
            ShortcutRegistrationStatus::Occupied
        },
    }
}

pub(crate) fn require_library_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "library" {
        Ok(())
    } else {
        Err("This command is unavailable from this window.".into())
    }
}

#[tauri::command]
pub fn get_shortcut_status(window: WebviewWindow) -> Result<ShortcutStatusDto, String> {
    require_library_window(&window)?;
    Ok(shortcut_status(
        crate::shortcut_settings::current(window.app_handle(), ShortcutAction::Capture),
        crate::shortcut_settings::is_registered(window.app_handle(), ShortcutAction::Capture),
    ))
}

#[tauri::command]
pub fn retry_shortcut(window: WebviewWindow) -> Result<ShortcutStatusDto, String> {
    require_library_window(&window)?;
    let app = window.app_handle();
    if let Err(error) = crate::shortcut_settings::retry(app, ShortcutAction::Capture) {
        log::warn!("[shortcut] retry failed: {error}");
    }
    Ok(shortcut_status(
        crate::shortcut_settings::current(app, ShortcutAction::Capture),
        crate::shortcut_settings::is_registered(app, ShortcutAction::Capture),
    ))
}

#[tauri::command]
pub fn set_capture_shortcut_editing(window: WebviewWindow, editing: bool) -> Result<(), String> {
    set_shortcut_editing(window, editing)
}

#[tauri::command]
pub fn set_shortcut_editing(window: WebviewWindow, editing: bool) -> Result<(), String> {
    require_library_window(&window)?;
    if editing && !window.is_focused().unwrap_or(false) {
        return Err("Could not change the shortcut.".into());
    }
    let bindings = window.state::<crate::shortcut_settings::ShortcutBindings>();
    if editing {
        bindings.set_library_focused(true);
    }
    bindings.set_editing(editing);
    crate::shortcut_settings::sync_editing_capture(window.app_handle());
    Ok(())
}

#[tauri::command]
pub fn set_capture_shortcut(
    window: WebviewWindow,
    shortcut: Option<String>,
) -> Result<ShortcutStatusDto, String> {
    require_library_window(&window)?;
    // Compatibility: the former capture-only API used null to restore default.
    let shortcut = shortcut.unwrap_or_else(|| crate::shortcut_settings::default_binding().to_string());
    crate::shortcut_settings::replace(window.app_handle(), ShortcutAction::Capture, Some(&shortcut))?;
    get_shortcut_status(window)
}

#[tauri::command]
pub fn get_shortcut_settings(window: WebviewWindow) -> Result<Vec<ShortcutSettingDto>, String> {
    if !shortcut_settings_read_allowed(window.label()) {
        return Err("This command is unavailable from this window.".into());
    }
    Ok(crate::shortcut_settings::settings(window.app_handle()))
}

pub(crate) fn shortcut_settings_read_allowed(label: &str) -> bool {
    // The control panel has a fixed native label; its recording session is a
    // query parameter. Only its read access is shared with Settings.
    matches!(label, "library" | "control-panel")
}

#[tauri::command]
pub fn set_action_shortcut(
    window: WebviewWindow,
    action: ShortcutAction,
    shortcut: Option<String>,
) -> Result<Vec<ShortcutSettingDto>, String> {
    require_library_window(&window)?;
    crate::shortcut_settings::replace(window.app_handle(), action, shortcut.as_deref())?;
    get_shortcut_settings(window)
}

#[tauri::command]
pub fn reset_action_shortcut(
    window: WebviewWindow,
    action: ShortcutAction,
) -> Result<Vec<ShortcutSettingDto>, String> {
    set_action_shortcut(window, action, action.default_binding().map(|key| key.to_string()))
}

#[tauri::command]
pub fn retry_action_shortcut(
    window: WebviewWindow,
    action: ShortcutAction,
) -> Result<Vec<ShortcutSettingDto>, String> {
    require_library_window(&window)?;
    // The UI reloads the row after failure and keeps its saved binding. Preserve
    // the reason (including media-key permission errors) instead of hiding it.
    crate::shortcut_settings::retry(window.app_handle(), action)?;
    get_shortcut_settings(window)
}

#[tauri::command]
pub fn open_settings(action: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let url = match action.as_str() {
            "openSettings" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            "openInputMonitoringSettings" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            }
            "openMicrophoneSettings" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            _ => return Err("unknown action".into()),
        };
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        let url =
            objc2_foundation::NSURL::URLWithString(&objc2_foundation::NSString::from_str(url))
                .ok_or_else(|| "bad url".to_string())?;
        workspace.openURL(&url);
    }
    #[cfg(windows)]
    {
        let url = match action.as_str() {
            "openMicrophoneSettings" => "ms-settings:privacy-microphone",
            "openSettings" => "ms-settings:privacy",
            _ => return Err("unknown action".into()),
        };
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", url])
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = action;
        // Screen sharing and microphone grants are handled by the desktop
        // portal dialogs; there is no single portable settings URL.
    }
    Ok(())
}

#[tauri::command]
pub async fn authorize_screenshot(window: WebviewWindow) -> Result<(), String> {
    require_library_window(&window)?;
    #[cfg(target_os = "linux")]
    {
        if !window.is_focused().unwrap_or(false) {
            return Err("Focus the please-guide-me Library before requesting screenshot access.".into());
        }
        let state = window.state::<AppState>();
        let _start_permit = state
            .capture_start
            .try_begin()
            .ok_or("Screen capture is already starting.")?;
        if state.capture.lock().unwrap().session.is_some() {
            return Err("A capture session is already active.".into());
        }
        crate::capture::linux::authorize_portal_screenshot()
            .await
            .map_err(|error| format!("Screenshot authorization failed: {error}"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Screenshot authorization is only available on Linux.".into())
    }
}

#[tauri::command]
pub fn quit_app(app: AppHandle) -> Result<(), String> {
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub fn get_recording_options(app: AppHandle) -> Result<RecordingOptions, String> {
    let options = {
        let state = app.state::<AppState>();
        let guard = state.saved_recording_options.lock().unwrap();
        guard.clone()
    };
    Ok(options)
}

#[tauri::command]
pub fn get_annotation_appearance(app: AppHandle) -> Result<AnnotationAppearance, String> {
    let appearance = {
        let state = app.state::<AppState>();
        let saved = *state.saved_annotation_appearance.lock().unwrap();
        saved
    };
    Ok(appearance)
}

#[tauri::command]
pub fn set_annotation_appearance(
    app: AppHandle,
    appearance: AnnotationAppearancePatch,
) -> Result<AnnotationAppearance, String> {
    let state = app.state::<AppState>();
    let mut saved = state.saved_annotation_appearance.lock().unwrap();
    let normalized = appearance.apply(*saved);
    crate::state::save_annotation_appearance(&app, &normalized)
        .map_err(|_| "The annotation preferences could not be saved.".to_string())?;
    *saved = normalized;
    // Emit while holding the preference lock so updates retain write order.
    let _ = app.emit("annotation-appearance-changed", normalized);
    Ok(normalized)
}

#[tauri::command]
pub fn set_recording_options(app: AppHandle, options: RecordingOptions) -> Result<(), String> {
    let normalized = options.preferences();
    let state = app.state::<AppState>();
    let mut saved = state.saved_recording_options.lock().unwrap();
    crate::state::save_recording_options(&app, &normalized)
        .map_err(|_| "The recording preferences could not be saved.".to_string())?;
    *saved = normalized;
    Ok(())
}

#[tauri::command]
pub fn get_gif_quality(app: AppHandle) -> Result<GifQuality, String> {
    Ok(crate::state::load_gif_quality(&app))
}

#[tauri::command]
pub fn set_gif_quality(app: AppHandle, quality: GifQuality) -> Result<GifQuality, String> {
    crate::state::save_gif_quality(&app, quality)
        .map_err(|_| "The GIF quality preference could not be saved.".to_string())?;
    Ok(quality)
}
