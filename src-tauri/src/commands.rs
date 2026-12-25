//! Tauri command surface and application orchestration.
//! Synchronous commands run on the main thread; heavy work is spawned onto
//! background threads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, Monitor, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

use crate::capture::current as capture_backend;
use crate::core::annotation::{AnnotationAppearance, AnnotationAppearancePatch, AnnotationDocument, AnnotationPixelSize};
use crate::core::asset::{CaptureAsset, CaptureKind};
use crate::core::geometry::Rect;
use crate::core::gif_quality::GifQuality;
use crate::core::library::{AssetLibraryError, AssetTagAction, EditorAnnotationState};
use crate::core::library_location::{
    self, LibraryAvailability, LibraryLocationError, LibraryStatusSnapshot,
};
use crate::core::policy::{RecordingOptions, RecordingOutputFormat};
use crate::core::recording_recovery::PendingRecording;
use crate::platform;
use crate::shortcut_settings::{
    RegistrationStatus as ShortcutRegistrationStatus, ShortcutAction, ShortcutSettingDto,
};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::state::RecoveryAction;
use crate::state::{
    emit_asset_content_changed, emit_error, emit_library_changed, emit_notice, emit_notice_local,
    emit_notice_on_monitor, emit_recording_state, show_completion_preview, ActiveRecording,
    AppState, ApprovedEditorSave, CaptureSession, CompletionPreviewDto, PendingCaptureCompletion,
    RecordingConfiguration, RecordingFlow, RecordingSaveJobDto, RecordingSaveJobGuard,
    StagedCaptureAnnotation, StagedEditorAnnotation,
};

// ---------------------------------------------------------------------------
// DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RectDto {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GifConversionStateDto {
    id: String,
    is_converting: bool,
    phase: &'static str,
    progress: Option<f64>,
    error: Option<String>,
}

fn publish_gif_state(app: &AppHandle, update: GifConversionStateDto) {
    let state = app.state::<AppState>();
    let id = uuid::Uuid::parse_str(&update.id).expect("internal GIF asset UUID");
    {
        let mut conversions = state.gif_conversions.lock().unwrap();
        if !update.is_converting { conversions.remove(&id); }
        else { conversions.insert(id, update.clone()); }
    }
    let _ = app.emit("gif-conversion-state", update);
}

#[tauri::command]
pub fn get_gif_conversion_states(app: AppHandle) -> Vec<GifConversionStateDto> {
    app.state::<AppState>().gif_conversions.lock().unwrap().values().cloned().collect()
}

impl From<&Rect> for RectDto {
    fn from(rect: &Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureContextDto {
    pub capture_id: uuid::Uuid,
    pub initial_mode: crate::state::CaptureMode,
    pub display_width: f64,
    pub display_height: f64,
    pub scale: f64,
    pub pixel_width: i64,
    pub pixel_height: i64,
    pub window_rects: Vec<RectDto>,
    pub source_application: Option<String>,
    pub guide_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetDto {
    pub id: String,
    pub kind: String,
    pub created_at: f64,
    pub filename: String,
    pub title: Option<String>,
    pub ocr_text: Option<String>,
    pub ocr_original_text: Option<String>,
    pub ocr_revision: Option<uuid::Uuid>,
    pub qr_text: Option<String>,
    pub tags: Vec<String>,
    pub pixel_width: i64,
    pub pixel_height: i64,
    pub duration: Option<f64>,
    pub file_size: Option<u64>,
    pub source_application: Option<String>,
    pub is_favorite: bool,
    pub trashed_at: Option<f64>,
    pub gif_eligible: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatusDto {
    location_label: String,
    is_default: bool,
    availability: LibraryAvailability,
}

impl From<LibraryStatusSnapshot> for LibraryStatusDto {
    fn from(status: LibraryStatusSnapshot) -> Self {
        Self {
            location_label: status.location_label,
            is_default: status.is_default,
            availability: status.availability,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetAvailabilityDto {
    status: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRecordingDto {
    id: String,
    created_at: f64,
}

pub(crate) fn asset_dto(asset: &CaptureAsset) -> AssetDto {
    AssetDto {
        id: asset.id.to_string(),
        kind: asset.kind.as_str().to_string(),
        created_at: asset.created_at,
        filename: asset.filename.clone(),
        title: asset.title.clone(),
        ocr_text: asset.ocr_text.clone(),
        ocr_original_text: asset.ocr_original_text.clone(),
        ocr_revision: asset.ocr_revision,
        qr_text: asset.qr_text.clone(),
        tags: asset.tags.clone(),
        pixel_width: asset.pixel_width,
        pixel_height: asset.pixel_height,
        duration: asset.duration,
        file_size: None,
        source_application: asset.source_application.clone(),
        is_favorite: asset.is_favorite,
        trashed_at: asset.trashed_at,
        gif_eligible: asset.kind == CaptureKind::Video
            && crate::core::policy::RecordingPolicy::is_gif_eligible(asset.duration),
    }
}

fn completion_asset_detail(asset: &CaptureAsset) -> String {
    let format = match asset.kind {
        CaptureKind::Image => "PNG",
        CaptureKind::Video => "MP4",
        CaptureKind::Gif => "GIF",
    };
    let mut parts = vec![format.to_string()];
    if let Some(duration) = asset.duration {
        parts.push(crate::core::policy::RecordingPolicy::elapsed_label(
            duration,
        ));
    }
    if asset.pixel_width > 0 && asset.pixel_height > 0 {
        parts.push(format!("{} × {}", asset.pixel_width, asset.pixel_height));
    }
    parts.join(" · ")
}


// ---------------------------------------------------------------------------
// Feature command modules
// ---------------------------------------------------------------------------

mod app;
mod capture;
mod capture_confirm;
mod capture_io;
mod editor;
mod library;
mod media;
mod recording;
mod recording_control;
mod recording_engine;
mod recording_finalize;
#[cfg(test)]
mod tests;

// Explicit module exports: add new public names here instead of using glob re-exports.
pub(crate) use app::{
    __cmd__authorize_screenshot, __cmd__get_annotation_appearance, __cmd__get_gif_quality, __cmd__get_language,
    __cmd__get_locale, __cmd__get_recording_options, __cmd__get_shortcut_settings, __cmd__get_shortcut_status,
    __cmd__log_frontend_error, __cmd__mic_supported, __cmd__open_settings, __cmd__platform_capabilities,
    __cmd__quit_app, __cmd__reset_action_shortcut, __cmd__retry_action_shortcut, __cmd__retry_shortcut,
    __cmd__set_action_shortcut, __cmd__set_annotation_appearance, __cmd__set_capture_shortcut, __cmd__set_capture_shortcut_editing,
    __cmd__set_gif_quality, __cmd__set_language, __cmd__set_recording_options, __cmd__set_shortcut_editing,
    __cmd__show_confirm_dialog, __tauri_command_name_authorize_screenshot, __tauri_command_name_get_annotation_appearance, __tauri_command_name_get_gif_quality,
    __tauri_command_name_get_language, __tauri_command_name_get_locale, __tauri_command_name_get_recording_options, __tauri_command_name_get_shortcut_settings,
    __tauri_command_name_get_shortcut_status, __tauri_command_name_log_frontend_error, __tauri_command_name_mic_supported, __tauri_command_name_open_settings,
    __tauri_command_name_platform_capabilities, __tauri_command_name_quit_app, __tauri_command_name_reset_action_shortcut, __tauri_command_name_retry_action_shortcut,
    __tauri_command_name_retry_shortcut, __tauri_command_name_set_action_shortcut, __tauri_command_name_set_annotation_appearance, __tauri_command_name_set_capture_shortcut,
    __tauri_command_name_set_capture_shortcut_editing, __tauri_command_name_set_gif_quality, __tauri_command_name_set_language, __tauri_command_name_set_recording_options,
    __tauri_command_name_set_shortcut_editing, __tauri_command_name_show_confirm_dialog, authorize_screenshot, get_annotation_appearance,
    get_gif_quality, get_language, get_locale, get_recording_options,
    get_shortcut_settings, get_shortcut_status, log_frontend_error, mic_supported,
    open_settings, platform_capabilities, quit_app, require_library_window,
    reset_action_shortcut, retry_action_shortcut, retry_shortcut, set_action_shortcut,
    set_annotation_appearance, set_capture_shortcut, set_capture_shortcut_editing, set_gif_quality,
    set_language, set_recording_options, set_shortcut_editing, show_confirm_dialog,
};

#[cfg(target_os = "linux")]
pub(crate) use app::{
    interface_language,
};

pub(crate) use capture::{
    __cmd__cancel_capture, __cmd__start_capture, __tauri_command_name_cancel_capture, __tauri_command_name_start_capture,
    cancel_capture, invalidate_capture_resources,
    restore_capture_origin, start_capture, teardown_cancelled_capture,
};

#[cfg(target_os = "linux")]
pub(crate) use capture::{
    linux_run_on_main, start_linux_capture_from_shortcut,
};

#[cfg(target_os = "linux")]
pub(crate) use capture::{
    finish_capture_link, prepare_capture_link,
};

#[cfg(not(target_os = "linux"))]
pub(crate) use capture::{
    open_capture_link, start_capture_with_mode,
};

pub(crate) use capture_confirm::{
    __cmd__confirm_capture, __cmd__prepare_capture_annotation, __tauri_command_name_confirm_capture, __tauri_command_name_prepare_capture_annotation,
    CaptureCopy, confirm_capture, edit_saved_capture, EDITOR_OPEN_FAILED,
    finalize_confirmed_capture_after_overlay_destroyed, prepare_capture_annotation, present_saved_capture, save_scroll_capture,
};

pub(crate) use capture_io::{
    __cmd__save_file_dialog, __tauri_command_name_save_file_dialog, restore_focus, save_file_dialog,
    validate_capture_png,
};

pub(crate) use editor::{
    __cmd__copy_capture_color, __cmd__copy_support_info, __cmd__copy_text, __cmd__edit_asset_tag,
    __cmd__edit_asset_tags, __cmd__get_asset_annotation_project, __cmd__open_library, __cmd__open_support_folder,
    __cmd__prepare_asset_annotation, __cmd__rename_asset, __cmd__retry_editor_copy, __cmd__update_asset,
    __tauri_command_name_copy_capture_color, __tauri_command_name_copy_support_info, __tauri_command_name_copy_text, __tauri_command_name_edit_asset_tag,
    __tauri_command_name_edit_asset_tags, __tauri_command_name_get_asset_annotation_project, __tauri_command_name_open_library, __tauri_command_name_open_support_folder,
    __tauri_command_name_prepare_asset_annotation, __tauri_command_name_rename_asset, __tauri_command_name_retry_editor_copy, __tauri_command_name_update_asset,
    copy_capture_color, copy_support_info, copy_text, edit_asset_tag,
    edit_asset_tags, editor_window_id, get_asset_annotation_project, open_library,
    open_support_folder, prepare_asset_annotation, rename_asset, retry_editor_copy,
    update_asset,
};

pub(crate) use library::{
    __cmd__batch_move_to_trash, __cmd__batch_permanently_delete, __cmd__batch_restore, __cmd__batch_set_favorite,
    __cmd__choose_library_location, __cmd__copy_asset, __cmd__copy_asset_file, __cmd__empty_trash,
    __cmd__get_asset, __cmd__get_asset_availability, __cmd__get_library_status, __cmd__get_recording_save_jobs,
    __cmd__list_assets, __cmd__list_pending_recordings, __cmd__locate_library, __cmd__move_to_trash,
    __cmd__open_asset, __cmd__open_editor, __cmd__permanently_delete, __cmd__pin_asset,
    __cmd__remove_missing_asset, __cmd__restore_asset, __cmd__restore_default_library, __cmd__restore_missing_asset,
    __cmd__retry_library, __cmd__retry_pending_recordings, __cmd__reveal_asset, __cmd__reveal_library,
    __cmd__set_favorite, __cmd__take_editor_open_request, __tauri_command_name_batch_move_to_trash, __tauri_command_name_batch_permanently_delete,
    __tauri_command_name_batch_restore, __tauri_command_name_batch_set_favorite, __tauri_command_name_choose_library_location, __tauri_command_name_copy_asset,
    __tauri_command_name_copy_asset_file, __tauri_command_name_empty_trash, __tauri_command_name_get_asset, __tauri_command_name_get_asset_availability,
    __tauri_command_name_get_library_status, __tauri_command_name_get_recording_save_jobs, __tauri_command_name_list_assets, __tauri_command_name_list_pending_recordings,
    __tauri_command_name_locate_library, __tauri_command_name_move_to_trash, __tauri_command_name_open_asset, __tauri_command_name_open_editor,
    __tauri_command_name_permanently_delete, __tauri_command_name_pin_asset, __tauri_command_name_remove_missing_asset, __tauri_command_name_restore_asset,
    __tauri_command_name_restore_default_library, __tauri_command_name_restore_missing_asset, __tauri_command_name_retry_library, __tauri_command_name_retry_pending_recordings,
    __tauri_command_name_reveal_asset, __tauri_command_name_reveal_library, __tauri_command_name_set_favorite, __tauri_command_name_take_editor_open_request,
    batch_move_to_trash, batch_permanently_delete, batch_restore, batch_set_favorite,
    choose_library_location, cleanup_verified_recovery, copy_asset, copy_asset_file,
    EditorCopyIntent, EditorOpenRequest, empty_trash, get_asset,
    get_asset_availability, get_library_status, get_recording_save_jobs, list_assets,
    list_pending_recordings, locate_library, move_to_trash, open_asset,
    open_editor, open_pinned_screenshot, parse_ids, permanently_delete,
    pin_asset, remove_missing_asset, restore_asset, restore_default_library,
    restore_missing_asset, retry_library, retry_pending_recordings, reveal_asset,
    reveal_library, set_favorite, take_editor_open_request,
};

pub(crate) use media::{
    __cmd__cancel_gif_conversion, __cmd__cancel_video_export, __cmd__convert_to_gif, __cmd__export_video_copy,
    __cmd__import_media, __cmd__paste_clipboard_image, __tauri_command_name_cancel_gif_conversion, __tauri_command_name_cancel_video_export,
    __tauri_command_name_convert_to_gif, __tauri_command_name_export_video_copy, __tauri_command_name_import_media, __tauri_command_name_paste_clipboard_image,
    cancel_gif_conversion, cancel_video_export, convert_to_gif, export_gif_file,
    export_video_copy, import_media, paste_clipboard_image, with_owned_gif_output,
};

pub(crate) use recording::{
    __cmd__cancel_recording_flow, __cmd__get_recording_state, __cmd__position_recording_controls, __cmd__recording_countdown_ready,
    __cmd__start_recording_flow, __tauri_command_name_cancel_recording_flow, __tauri_command_name_get_recording_state, __tauri_command_name_position_recording_controls,
    __tauri_command_name_recording_countdown_ready, __tauri_command_name_start_recording_flow, cancel_recording_flow, cleanup_abandoned_recording,
    close_recording_windows, create_control_panel, create_keys_window, create_ripple_window,
    discard_active_recording, get_recording_state, position_recording_controls, recording_countdown_ready,
    recover_completed_recording, recover_failed_resume, reset_recording_session,
    show_recording_startup_failure, start_recording_flow, startup_is_current, stop_click_monitor,
    stop_key_monitor, take_completed_recording_segments,
};

#[cfg(not(target_os = "linux"))]
pub(crate) use recording::{
    create_recording_region,
};

pub(crate) use recording_control::{
    __cmd__pause_recording, __cmd__resume_recording, __cmd__stop_recording, __tauri_command_name_pause_recording,
    __tauri_command_name_resume_recording, __tauri_command_name_stop_recording, pause_recording, perform_recording_shortcut,
    resume_recording, stop_failed_recording, stop_recording,
};

pub(crate) use recording_engine::{
    __cmd__begin_recording, __tauri_command_name_begin_recording, begin_recording, prepare_encoder,
    recording_channels, recording_encoder_error_notice, recording_start_error_notice,
    start_encoder, start_recorder,
};

pub(crate) use recording_finalize::{
    finalize_recording, import_recovery_output, RecordingFinalizeMetadata,
};
