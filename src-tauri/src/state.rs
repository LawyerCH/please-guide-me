//! AppModel equivalent — coordinates capture, library operations, recording
//! state, and transient feedback across the Tauri windows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

use crate::capture::{CapturedDisplay, PlatformRecorder};
use crate::core::annotation::{AnnotationAppearance, AnnotationDocument};
use crate::core::asset::CaptureAsset;
use crate::core::geometry::Rect;
use crate::core::gif_quality::GifQuality;
use crate::core::library::AssetLibrary;
use crate::core::library_location::LibraryContext;
use crate::core::policy::RecordingOptions;
use crate::core::recording_recovery::RecordingRecoveryStore;
use crate::record::SegmentEncoder;

pub struct AppState {
    pub library: std::sync::Mutex<LibraryContext>,
    pub library_transition: std::sync::Mutex<()>,
    pub(crate) capture_schedule: CaptureScheduleGate,
    pub(crate) capture_start: CaptureStartGate,
    pub capture: std::sync::Mutex<CaptureFlow>,
    /// Successful capture feedback waits here until the owner overlay has
    /// actually been destroyed. Creating another WebView from the synchronous
    /// confirmation IPC can block WebView2 before its response is delivered.
    pub(crate) scroll_capture: crate::scroll_capture::ScrollCaptureState,
    pub pending_capture_completion: std::sync::Mutex<Option<PendingCaptureCompletion>>,
    /// Bounded session-only origins for toolbar/completion-card references.
    pub capture_pin_placements: std::sync::Mutex<crate::core::pin_placement::RecentCapturePinPlacements>,
    pub recording: std::sync::Mutex<RecordingFlow>,
    /// Finalization outlives the live recording session and can overlap a new
    /// capture. These transient jobs are never written as library assets.
    pub recording_save_jobs: std::sync::Mutex<RecordingSaveJobs>,
    pub saved_annotation_appearance: std::sync::Mutex<AnnotationAppearance>,
    pub saved_recording_options: std::sync::Mutex<RecordingOptions>,
    pub recording_recovery: std::sync::Mutex<RecordingRecoveryStore>,
    pub recording_recovery_transition: std::sync::Mutex<()>,
    pub gif_controls: std::sync::Mutex<HashMap<uuid::Uuid, crate::gif::GifControl>>,
    pub gif_conversions: std::sync::Mutex<HashMap<uuid::Uuid, crate::commands::GifConversionStateDto>>,
    /// Active click monitor (ripple source), installed only for recordings
    /// that explicitly enable click highlights and removed when they finish.
    pub click_monitor:
        std::sync::Mutex<Option<Box<dyn crate::platform::ClickMonitorHandle + Send>>>,
    /// Active key monitor (keystroke overlay source), installed only for
    /// recordings that explicitly enable keystroke display and removed when
    /// they finish.
    pub key_monitor:
        std::sync::Mutex<Option<Box<dyn crate::platform::KeyMonitorHandle + Send>>>,
    pub ocr_providers: Arc<crate::ocr_controller::OcrProviderManager>,
    pub(crate) screenshot_ocr: crate::screenshot_ocr::ScreenshotOcrIndex,
    pub qr_requests: Arc<crate::qr_controller::QrRequests>,
    pub ocr_requests: Arc<crate::ocr_controller::OcrRequestController>,
    /// One bounded annotation snapshot per live editor window. A save consumes
    /// the snapshot; destroying the window discards it.
    pub editor_annotations: std::sync::Mutex<HashMap<String, StagedEditorAnnotation>>,
    /// One native-save-panel destination per live editor window. The renderer
    /// receives only the opaque token; a save consumes both token and path.
    pub editor_save_destinations: std::sync::Mutex<HashMap<String, ApprovedEditorSave>>,
    /// Retain QR and copy intents until the matching editor registers its listener.
    pub editor_open_requests: std::sync::Mutex<HashMap<String, crate::commands::EditorOpenRequest>>,
    remote_ocr: std::sync::OnceLock<Option<crate::remote_ocr::RemoteOcrClient>>,
}

/// Coalesces native shortcut and tray requests before dispatch. The owned
/// permit can move into either the scheduled main-thread closure or the
/// Windows startup thread, so the gate remains closed while that invocation is
/// queued, executing, or waiting for a bounded platform capture to return.
#[derive(Clone, Default)]
pub(crate) struct CaptureScheduleGate(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl CaptureScheduleGate {
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn is_active(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn try_begin(&self) -> Option<CaptureSchedulePermit> {
        self.0
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .ok()
            .map(|_| CaptureSchedulePermit {
                gate: std::sync::Arc::clone(&self.0),
            })
    }
}

pub(crate) struct CaptureSchedulePermit {
    gate: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for CaptureSchedulePermit {
    fn drop(&mut self) {
        self.gate.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct CaptureStartGate(std::sync::atomic::AtomicBool);

impl CaptureStartGate {
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn is_active(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Allows only one native display freeze to be in flight. Windows Graphics
    /// Capture can pump another shortcut event before its first frame arrives;
    /// a second `start_capture` must fail fast instead of waiting on a mutex
    /// already held by the first invocation.
    pub(crate) fn try_begin(&self) -> Option<CaptureStartPermit<'_>> {
        self.0
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .ok()
            .map(|_| CaptureStartPermit { gate: self })
    }
}

pub(crate) struct CaptureStartPermit<'a> {
    gate: &'a CaptureStartGate,
}

impl Drop for CaptureStartPermit<'_> {
    fn drop(&mut self) {
        self.gate
            .0
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

#[derive(Default)]
pub struct CaptureFlow {
    pub session: Option<CaptureSession>,
}

impl CaptureFlow {
    /// Invalidates a destroyed overlay owner. The final owner atomically
    /// consumes the session so a later `start_capture` cannot reuse a frozen
    /// context with no live overlay.
    pub fn destroy_overlay(&mut self, label: &str) -> Option<(uuid::Uuid, Option<CaptureSession>)> {
        let session = self.session.as_mut()?;
        if !session.overlay_labels.iter().any(|owner| owner == label) {
            return None;
        }
        let capture_id = session.capture_id;
        session.overlay_labels.retain(|owner| owner != label);
        let ended_session = if session.overlay_labels.is_empty() {
            self.session.take()
        } else {
            None
        };
        Some((capture_id, ended_session))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureMode {
    Screenshot,
    Record,
    Ocr,
    Guide,
}

#[derive(Clone)]
pub struct CaptureSession {
    pub capture_id: uuid::Uuid,
    pub initial_mode: CaptureMode,
    pub display: CapturedDisplay,
    pub source_application: Option<String>,
    /// Platform-owned overlay hint for guide captures, resolved from the adapter registry.
    pub guide_hint: Option<String>,
    /// PID of the application that was frontmost before capture started.
    pub return_pid: Option<u32>,
    /// True when please-guide-me itself was frontmost at capture start.
    pub was_kiri_frontmost: bool,
    /// Library windows hidden for the capture session.
    pub hidden_windows: Vec<String>,
    pub overlay_labels: Vec<String>,
    /// Present only after an overlay with committed marks stages the matching
    /// selection/document pair. Confirmation consumes the whole session.
    pub annotation: Option<StagedCaptureAnnotation>,
}

pub struct PendingCaptureCompletion {
    pub session: CaptureSession,
    pub preview: CompletionPreviewDto,
    pub monitor: Option<Monitor>,
    pub pin_on_top: bool,
}

#[derive(Debug, Clone)]
pub struct StagedCaptureAnnotation {
    pub token: uuid::Uuid,
    pub selection: Rect,
    pub document: AnnotationDocument,
}

#[derive(Debug, Clone)]
pub struct StagedEditorAnnotation {
    pub token: uuid::Uuid,
    pub document: AnnotationDocument,
    /// Backend-derived crop of the exact content-addressed clean source.
    pub replacement_source_png: Option<Vec<u8>>,
    pub output_size: (i64, i64),
    /// Content-addressed baseline returned when the editor loaded its source.
    pub revision_sha256: String,
}

#[derive(Debug)]
pub struct ApprovedEditorSave {
    pub token: uuid::Uuid,
    pub path: PathBuf,
}

impl Default for RecordingFlow {
    fn default() -> Self {
        Self {
            return_pid: None,
            was_kiri_frontmost: false,
            hidden_windows: Vec::new(),
            is_starting: false,
            is_recording: false,
            is_paused: false,
            is_transitioning: false,
            is_finalizing: false,
            elapsed_before_segment: 0.0,
            started_at: None,
            segments: Vec::new(),
            configuration: None,
            startup_token: None,
            active: None,
            completion_monitor: None,
            session_id: uuid::Uuid::nil(),
            controls_presented: false,
            ink: Default::default(),
        }
    }
}

pub struct RecordingFlow {
    /// Stable identity for timer/finalization work owned by this session.
    pub session_id: uuid::Uuid,
    /// PID of the app that was frontmost before capture (focus restoration).
    pub return_pid: Option<u32>,
    pub was_kiri_frontmost: bool,
    /// Please-guide-me surfaces hidden when this recording started; restored
    /// after the native capture session ends (or on cancel/failure).
    pub hidden_windows: Vec<String>,
    /// Native non-activating show does not update Tao's visibility on Windows.
    /// Track presentation per recording rather than repeatedly showing on resize.
    pub controls_presented: bool,
    pub ink: crate::recording_annotations::RecordingInk,
    pub is_starting: bool,
    pub is_recording: bool,
    pub is_paused: bool,
    pub is_transitioning: bool,
    pub is_finalizing: bool,
    pub elapsed_before_segment: f64,
    pub started_at: Option<Instant>,
    pub segments: Vec<PathBuf>,
    pub configuration: Option<RecordingConfiguration>,
    /// Identifies the one asynchronous encoder-preparation task allowed to
    /// attach capture resources to this session. Resetting the flow clears
    /// the token, so a cancelled or superseded task cannot start recording.
    pub(crate) startup_token: Option<uuid::Uuid>,
    pub active: Option<ActiveRecording>,
    /// Display where the recording selection originated. The control panel is
    /// draggable, so its final display is not a reliable completion target.
    pub completion_monitor: Option<Monitor>,
}

impl RecordingFlow {
    /// Called under the same lock that hands the segment to finalization.
    /// A delayed failure from a previous session cannot stop a new one.
    pub fn capture_failed(&self, session_id: uuid::Uuid) -> bool {
        if self.session_id != session_id || self.is_transitioning || self.is_finalizing {
            return false;
        }
        let Some(active) = self.active.as_ref() else { return false };
        #[cfg(target_os = "linux")]
        if active.encoder.as_ref().is_some_and(|encoder| encoder.unexpected_failure().is_some()) {
            return true;
        }
        active.recorder.as_ref().is_some_and(|recorder| recorder.unexpected_failure().is_some())
    }

    pub fn shortcuts_active(&self) -> bool {
        !self.is_starting && !self.is_finalizing
            && (self.is_recording || self.is_paused || self.is_transitioning)
    }

    /// Check at the command's mutation lock, not only when its event is queued.
    /// A delayed shortcut must never act on a replacement recording/countdown.
    pub fn accepts_recording_action(&self, expected_session: Option<uuid::Uuid>) -> bool {
        expected_session.is_none_or(|id| self.session_id == id && self.shortcuts_active())
    }

    pub fn claim_controls_presentation(&mut self, session_id: uuid::Uuid) -> bool {
        if self.session_id != session_id || self.configuration.is_none()
            || self.is_finalizing || self.controls_presented {
            return false;
        }
        self.controls_presented = true;
        true
    }

    pub fn recording_origin_to_restore(&self, frontmost_pid: Option<u32>) -> Option<u32> {
        if !self.was_kiri_frontmost && frontmost_pid == Some(std::process::id()) {
            self.return_pid
        } else {
            None
        }
    }

    /// A stale countdown must never start/cancel a replacement or active recording.
    pub fn pending_start_is_current(&self, session_id: uuid::Uuid) -> bool {
        self.session_id == session_id
            && self.is_starting
            && self.configuration.is_some()
            && !self.is_recording
            && !self.is_paused
            && !self.is_transitioning
            && !self.is_finalizing
    }

    /// Claims the pending recording session for asynchronous preparation.
    /// A second begin request is ignored while the first claim is live.
    pub fn claim_startup(&mut self) -> Option<uuid::Uuid> {
        if self.configuration.is_none()
            || self.startup_token.is_some()
            || self.is_recording
            || self.is_paused
            || self.is_transitioning
            || self.is_finalizing
        {
            return None;
        }
        let token = uuid::Uuid::new_v4();
        self.startup_token = Some(token);
        self.is_starting = true;
        Some(token)
    }

    pub fn startup_is_current(&self, token: uuid::Uuid) -> bool {
        self.startup_token == Some(token)
    }

    /// Publishes a fully started recorder only if its preparation task still
    /// owns this session. The caller receives stale resources back to stop.
    pub fn complete_startup(
        &mut self,
        token: uuid::Uuid,
        active: ActiveRecording,
    ) -> Result<(), ActiveRecording> {
        if !self.startup_is_current(token) {
            return Err(active);
        }
        self.startup_token = None;
        self.is_starting = false;
        self.is_recording = true;
        self.is_paused = false;
        self.started_at = Some(Instant::now());
        self.active = Some(active);
        Ok(())
    }

    /// Resets only when the named asynchronous startup still owns the flow.
    /// This protects a newer session from a late failure in an older task.
    pub fn take_if_startup_is_current(&mut self, token: uuid::Uuid) -> Option<RecordingFlow> {
        self.startup_is_current(token)
            .then(|| self.take_and_reset())
    }

    /// Restores the stable paused state after a resume attempt fails. Prior
    /// segments and configuration remain available so the user can retry or
    /// stop and save what was already recorded.
    pub fn recover_failed_resume(&mut self) -> Option<ActiveRecording> {
        self.is_starting = false;
        self.is_recording = false;
        self.is_paused = true;
        self.is_transitioning = false;
        self.is_finalizing = false;
        self.started_at = None;
        self.active.take()
    }

    /// Transfers finalized segment files to the caller before a failed live
    /// segment resets the session. Keeping these paths out of the abandoned
    /// flow prevents generic cleanup from deleting already-valid recording
    /// data while it is being imported as a partial recording.
    pub fn take_completed_segments(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.segments)
    }

    /// Atomically moves every session-owned resource out and leaves an idle
    /// flow. Callers can then stop native handles and delete temporary files
    /// without holding the recording mutex.
    pub fn take_and_reset(&mut self) -> RecordingFlow {
        std::mem::take(self)
    }
}

#[derive(Debug, Clone)]
pub struct RecordingConfiguration {
    #[cfg_attr(windows, allow(dead_code))]
    pub display_id: u32,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub display_identity: Option<crate::capture::DisplayIdentity>,
    /// Display-local, top-left orientation, in points.
    pub region: crate::core::geometry::Rect,
    /// Global display frame in points (top-left orientation).
    pub screen_frame: crate::core::geometry::Rect,
    pub backing_scale: f64,
    pub options: RecordingOptions,
    /// Fixed at the start, even if preferences change while recording.
    pub gif_quality: GifQuality,
}

#[derive(Default)]
pub struct ActiveRecording {
    pub encoder: Option<SegmentEncoder>,
    pub recorder: Option<Box<dyn PlatformRecorder + Send>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStateDto {
    pub is_starting: bool,
    pub is_recording: bool,
    pub is_paused: bool,
    pub is_transitioning: bool,
    pub is_finalizing: bool,
    pub elapsed: f64,
    pub elapsed_label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingSaveJobDto {
    pub id: String,
    pub kind: String,
    pub created_at: String,
    pub duration: Option<f64>,
    pub pixel_width: i64,
    pub pixel_height: i64,
}

#[derive(Default)]
pub struct RecordingSaveJobs {
    jobs: HashMap<String, RecordingSaveJobDto>,
}

impl RecordingSaveJobs {
    #[cfg(any(windows, test))]
    pub(crate) fn is_active(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub fn begin(&mut self, job: RecordingSaveJobDto) {
        self.jobs.insert(job.id.clone(), job);
    }

    pub fn finish(&mut self, id: &str) {
        self.jobs.remove(id);
    }

    pub fn snapshot(&self) -> Vec<RecordingSaveJobDto> {
        let mut jobs: Vec<_> = self.jobs.values().cloned().collect();
        jobs.sort_by(|left, right| {
            right.created_at.cmp(&left.created_at).then_with(|| left.id.cmp(&right.id))
        });
        jobs
    }
}

/// Owns one background save independently of RecordingFlow::take_and_reset.
/// Publishing under the registry lock preserves event order between workers.
pub struct RecordingSaveJobGuard {
    app: AppHandle,
    id: String,
}

impl RecordingSaveJobGuard {
    pub fn begin(app: &AppHandle, job: RecordingSaveJobDto) -> Self {
        let state = app.state::<AppState>();
        let mut jobs = state.recording_save_jobs.lock().unwrap();
        let id = job.id.clone();
        jobs.begin(job);
        let _ = app.emit("recording-save-jobs", jobs.snapshot());
        Self { app: app.clone(), id }
    }
}

impl Drop for RecordingSaveJobGuard {
    fn drop(&mut self) {
        let state = self.app.state::<AppState>();
        {
            let mut jobs = state.recording_save_jobs.lock().unwrap();
            jobs.finish(&self.id);
            let _ = self.app.emit("recording-save-jobs", jobs.snapshot());
        }
        // Refresh both successful imports and the existing recovery banner
        // before the frontend retires this job's placeholder.
        emit_library_changed(&self.app);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeDto {
    pub id: String,
    pub title: String,
    pub symbol: String,
    /// Optional display time for the passive toast; short status notices
    /// keep the renderer's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dwell_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionPreviewDto {
    pub id: String,
    pub phase: String,
    pub asset_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub gif_eligible: bool,
    pub copied: bool,
    pub copy_deferred: bool,
}

impl CompletionPreviewDto {
    pub fn processing(id: String, kind: &str, title: &str, detail: &str) -> Self {
        Self {
            id,
            phase: "processing".into(),
            asset_id: None,
            kind: kind.into(),
            title: title.into(),
            detail: detail.into(),
            gif_eligible: false,
            copied: false,
            copy_deferred: false,
        }
    }

    pub fn ready(
        id: String,
        asset: &CaptureAsset,
        title: &str,
        detail: String,
        copied: bool,
    ) -> Self {
        Self {
            id,
            phase: "ready".into(),
            asset_id: Some(asset.id.to_string()),
            kind: asset.kind.as_str().into(),
            title: title.into(),
            detail,
            gif_eligible: asset.kind == crate::core::asset::CaptureKind::Video
                && crate::core::policy::RecordingPolicy::is_gif_eligible(asset.duration),
            copied,
            copy_deferred: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDto {
    pub message: String,
    pub recovery: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryAction {
    OpenSettings,
    QuitKiri,
    OpenInputMonitoringSettings,
    OpenMicrophoneSettings,
    #[cfg(target_os = "linux")]
    AuthorizeScreenshot,
}

impl AppState {
    pub fn new(app: &AppHandle) -> anyhow::Result<Self> {
        let config_dir = app.path().app_config_dir()?;
        let default_root = AssetLibrary::default_root_url()
            .or_else(|| dirs::data_local_dir().map(|dir| dir.join("kiri")))
            .ok_or_else(|| anyhow::anyhow!("the default please-guide-me library path is unavailable"))?;
        let library = LibraryContext::open(default_root, config_dir.clone())?;
        let recording_recovery = RecordingRecoveryStore::new(
            app.path().app_local_data_dir()?.join("Recording Recovery"),
        );
        let ocr_providers = Arc::new(crate::ocr_controller::OcrProviderManager::open(&config_dir));
        Ok(Self {
            library: std::sync::Mutex::new(library),
            library_transition: std::sync::Mutex::new(()),
            capture_schedule: Default::default(),
            capture_start: Default::default(),
            capture: Default::default(),
            scroll_capture: Default::default(),
            pending_capture_completion: Default::default(),
            capture_pin_placements: Default::default(),
            recording: Default::default(),
            recording_save_jobs: Default::default(),
            saved_annotation_appearance: std::sync::Mutex::new(AnnotationAppearance::default()),
            saved_recording_options: std::sync::Mutex::new(RecordingOptions::default()),
            recording_recovery: std::sync::Mutex::new(recording_recovery),
            recording_recovery_transition: std::sync::Mutex::new(()),
            gif_controls: Default::default(),
            gif_conversions: Default::default(),
            click_monitor: std::sync::Mutex::new(None),
            key_monitor: std::sync::Mutex::new(None),
            ocr_providers,
            screenshot_ocr: crate::screenshot_ocr::ScreenshotOcrIndex::open(&config_dir),
            qr_requests: Default::default(),
            ocr_requests: Arc::new(crate::ocr_controller::OcrRequestController::default()),
            editor_annotations: Default::default(),
            editor_save_destinations: Default::default(),
            editor_open_requests: Default::default(),
            remote_ocr: std::sync::OnceLock::new(),
        })
    }

    /// Remote OCR is opt-in, so avoid constructing TLS/proxy connection pools
    /// for the common local-only path. A failed initialization is cached too,
    /// preventing repeated setup work during one app session.
    pub fn remote_ocr(&self) -> Option<crate::remote_ocr::RemoteOcrClient> {
        self.remote_ocr
            .get_or_init(|| crate::remote_ocr::RemoteOcrClient::new().ok())
            .clone()
    }
}

// ---------------------------------------------------------------------------
// Frontend notifications
// ---------------------------------------------------------------------------

pub fn emit_notice(app: &AppHandle, title: String, symbol: String) {
    let notice = NoticeDto {
        id: uuid::Uuid::new_v4().to_string(),
        title,
        symbol,
        dwell_ms: None,
    };
    show_completion_toast(app, &notice, None);
}

/// Completion notice pinned to the monitor where the originating please-guide-me window
/// was shown. Capture and recording windows may be closed before the work
/// finishes, so their monitor must be retained by the caller.
pub fn emit_notice_on_monitor(
    app: &AppHandle,
    title: String,
    symbol: String,
    monitor: Option<Monitor>,
) {
    let notice = NoticeDto {
        id: uuid::Uuid::new_v4().to_string(),
        title,
        symbol,
        dwell_ms: None,
    };
    show_completion_toast(app, &notice, monitor);
}

/// Passive notice that stays long enough to be read. Used for full-sentence
/// hints, which also get a taller card so wrapped translations are not clipped.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn emit_hint(app: &AppHandle, title: String, symbol: String, dwell_ms: u64) {
    let notice = NoticeDto {
        id: uuid::Uuid::new_v4().to_string(),
        title,
        symbol,
        dwell_ms: Some(dwell_ms),
    };
    show_completion_toast(app, &notice, None);
}

/// True while please-guide-me's resident feedback window is on screen. A passive hint
/// must not take that window from a completion card or an undo prompt.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn toast_is_visible(app: &AppHandle) -> bool {
    app.get_webview_window("toast")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

/// Library-scoped notice: shown only inside the library window, never as a
/// global toast. Used for in-library feedback (moved to trash, restored,
/// deleted, emptied) where the user is already looking at the library and a
/// floating toast at the screen corner would be noise.
pub fn emit_notice_local(app: &AppHandle, title: String, symbol: String) {
    let notice = NoticeDto {
        id: uuid::Uuid::new_v4().to_string(),
        title,
        symbol,
        dwell_ms: None,
    };
    let _ = app.emit("notice", notice);
}

/// Opens a FULL-SCREEN destructive-confirmation overlay (borderless,
/// transparent, always-on-top, covering the whole primary display). The
/// ConfirmWindow frontend dims the screen and shows a centered card; on
/// confirm it runs the requested action and closes itself. Callers dispatch
/// creation outside synchronous Windows IPC and native event callbacks. This makes
/// irreversible operations (empty trash, permanent delete) unmistakable
/// instead of a small in-window modal.
pub fn show_confirm_dialog(
    app: &AppHandle,
    kind: String,
    title: String,
    message: String,
    confirm_label: String,
    ids: Vec<String>,
    localize: bool,
) -> Result<(), String> {
    let localize_query = if localize { "&localize=1" } else { "" };
    let label = "confirm";
    let window = match app.get_webview_window(label) {
        Some(window) => window,
        None => {
            let (win_w, win_h) = match app.primary_monitor() {
                Ok(Some(monitor)) => {
                    let size = *monitor.size();
                    let scale = monitor.scale_factor();
                    (size.width as f64 / scale, size.height as f64 / scale)
                }
                _ => (1440.0, 900.0),
            };
            let ids_query = if ids.is_empty() {
                String::new()
            } else {
                format!("&ids={}", urlencode(&ids.join(",")))
            };
            let builder = WebviewWindowBuilder::new(
                app,
                label,
                WebviewUrl::App(
                    format!(
                        "index.html?window=confirm&kind={}&title={}&message={}&confirmLabel={}{ids_query}{localize_query}",
                        urlencode(&kind),
                        urlencode(&title),
                        urlencode(&message),
                        urlencode(&confirm_label),
                    )
                    .into(),
                ),
            )
            .title("kiri")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(true)
            .inner_size(win_w, win_h)
            .position(0.0, 0.0);
            let window = builder.build().map_err(|error| error.to_string())?;
            // The initial URL already contains the request. Navigating again
            // during startup can race the new WebView's first render.
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())?;
            return Ok(());
        }
    };
    // If a confirm window already exists (e.g. re-triggered), reload it with
    // the new content rather than stacking dialogs.
    let ids_query = if ids.is_empty() {
        String::new()
    } else {
        format!("&ids={}", urlencode(&ids.join(",")))
    };
    let url = format!(
        "index.html?window=confirm&kind={}&title={}&message={}&confirmLabel={}{ids_query}{localize_query}",
        urlencode(&kind),
        urlencode(&title),
        urlencode(&message),
        urlencode(&confirm_label),
    );
    window.eval(format!("location.href = '{}'", url.replace('\'', "\\'")))
        .map_err(|error| error.to_string())?;
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())
}

/// Shows the notice as a borderless always-on-top toast near the top-center of
/// the display where the operation happened. Screenshots and recordings
/// return focus to the source application, so the library-window notice alone
/// is easy to miss. One resident window is reused and repositioned before
/// every notice, including after please-guide-me moves between displays.
#[cfg(target_os = "linux")]
fn linux_recording_hides_feedback(app: &AppHandle) -> bool {
    app.try_state::<AppState>().is_some_and(|state| {
        // A caller may already own this lock. In that case omit feedback
        // rather than deadlocking or recording one of please-guide-me's own windows.
        state
            .recording
            .try_lock()
            .map(|recording| {
                // Finalizing begins before the capture worker has stopped. Keep
                // feedback hidden until reset removes the configuration.
                recording.configuration.is_some()
            })
            .unwrap_or(true)
    })
}

fn show_completion_toast(app: &AppHandle, notice: &NoticeDto, monitor: Option<Monitor>) {
    #[cfg(windows)]
    {
        let app = app.clone();
        let notice = notice.clone();
        if let Err(error) = crate::window_tasks::dispatch(move || {
            show_completion_toast_inner(&app, &notice, monitor);
        }) {
            log::error!("[toast] could not schedule notice: {error}");
        }
    }
    #[cfg(not(windows))]
    show_completion_toast_inner(app, notice, monitor);
}

fn show_completion_toast_inner(app: &AppHandle, notice: &NoticeDto, monitor: Option<Monitor>) {
    #[cfg(target_os = "linux")]
    {
        if !gtk::is_initialized_main_thread() {
            let handle = app.clone();
            let notice = notice.clone();
            let _ =
                app.run_on_main_thread(move || show_completion_toast_inner(&handle, &notice, monitor));
            return;
        }
        if linux_recording_hides_feedback(app) {
            return;
        }
    }
    let label = "toast";
    let height = if notice.dwell_ms.is_some() { 72.0 } else { 60.0 };
    let dwell = notice
        .dwell_ms
        .map(|dwell| format!("&dwellMs={dwell}"))
        .unwrap_or_default();
    let window = match app.get_webview_window(label) {
        Some(window) => window,
        None => {
            let builder = WebviewWindowBuilder::new(
                app,
                label,
                WebviewUrl::App(
                    format!(
                        "index.html?window=toast&title={}&symbol={}{dwell}",
                        urlencode(&notice.title),
                        urlencode(&notice.symbol),
                    )
                    .into(),
                ),
            )
            .title("kiri")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .content_protected(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .inner_size(360.0, height)
            .position(0.0, 0.0);
            let window = match builder.build() {
                Ok(window) => window,
                Err(error) => {
                    log::error!("[toast] passive window creation failed: {error}");
                    return;
                }
            };
            window
        }
    };

    let target_monitor = monitor
        .or_else(|| focused_kiri_monitor(app))
        .or_else(|| {
            let cursor = app.cursor_position().ok()?;
            app.monitor_from_point(cursor.x, cursor.y).ok().flatten()
        })
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(monitor) = target_monitor {
        position_completion_toast(&window, &monitor, height);
    }

    // Content is delivered via event so the resident window can update in
    // place (initial render reads the URL params above).
    // tao's Linux CursorIgnoreEvents path unwraps GdkWindow and panics if the
    // toast is not realized yet. Keep the notice clickable on Linux instead.
    #[cfg(not(target_os = "linux"))]
    let _ = window.set_ignore_cursor_events(true);
    let _ = window.set_content_protected(true);
    crate::platform::set_window_capture_excluded(app, label, true);
    let _ = window.emit("toast", notice.clone());
    crate::platform::show_window_without_activation(
        app,
        label,
        crate::platform::TransientWindowRole::CompletionFeedback,
    );
    log::info!("[toast] passive notice presented");
}

/// Shows an interactive completion card in the same resident global-feedback
/// window used by passive notices. The window is visible without taking focus;
/// it accepts pointer input only while the completion card is active.
pub fn show_completion_preview(
    app: &AppHandle,
    preview: &CompletionPreviewDto,
    monitor: Option<Monitor>,
) {
    #[cfg(windows)]
    {
        let app = app.clone();
        let preview = preview.clone();
        if let Err(error) = crate::window_tasks::dispatch(move || {
            show_completion_preview_inner(&app, &preview, monitor);
        }) {
            log::error!("[toast] could not schedule preview: {error}");
        }
    }
    #[cfg(not(windows))]
    show_completion_preview_inner(app, preview, monitor);
}

fn show_completion_preview_inner(
    app: &AppHandle,
    preview: &CompletionPreviewDto,
    monitor: Option<Monitor>,
) {
    #[cfg(target_os = "linux")]
    {
        if !gtk::is_initialized_main_thread() {
            let handle = app.clone();
            let preview = preview.clone();
            let _ =
                app.run_on_main_thread(move || show_completion_preview_inner(&handle, &preview, monitor));
            return;
        }
        if linux_recording_hides_feedback(app) {
            return;
        }
    }
    let height = if preview.phase == "failed" { if preview.asset_id.is_none() { 144.0 } else { 224.0 } } else { 124.0 };
    let label = "toast";
    let asset_id = preview.asset_id.as_deref().unwrap_or_default();
    let initial_url = format!(
        "index.html?window=toast&mode=completion&id={}&phase={}&assetId={}&kind={}&title={}&detail={}&gifEligible={}&copied={}&copyDeferred={}",
        urlencode(&preview.id),
        urlencode(&preview.phase),
        urlencode(asset_id),
        urlencode(&preview.kind),
        urlencode(&preview.title),
        urlencode(&preview.detail),
        preview.gif_eligible,
        preview.copied,
        preview.copy_deferred,
    );
    let window = match app.get_webview_window(label) {
        Some(window) => window,
        None => {
            let builder =
                WebviewWindowBuilder::new(app, label, WebviewUrl::App(initial_url.into()))
                    .title("kiri")
                    .decorations(false)
                    .transparent(true)
                    .shadow(false)
                    .content_protected(true)
                    .always_on_top(true)
                    .skip_taskbar(true)
                    .resizable(false)
                    .focused(false)
                    .visible(false)
                    .inner_size(360.0, height)
                    .position(0.0, 0.0);
            let window = match builder.build() {
                Ok(window) => window,
                Err(error) => {
                    log::error!("[toast] completion window creation failed: {error}");
                    return;
                }
            };
            window
        }
    };

    let target_monitor = monitor
        .or_else(|| focused_kiri_monitor(app))
        .or_else(|| {
            let cursor = app.cursor_position().ok()?;
            app.monitor_from_point(cursor.x, cursor.y).ok().flatten()
        })
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(monitor) = target_monitor {
        position_completion_toast(&window, &monitor, height);
    }

    #[cfg(not(target_os = "linux"))]
    let _ = window.set_ignore_cursor_events(preview.phase == "processing");
    let _ = window.set_content_protected(true);
    crate::platform::set_window_capture_excluded(app, label, true);
    let _ = window.emit("completion-preview", preview.clone());
    crate::platform::show_window_without_activation(
        app,
        label,
        crate::platform::TransientWindowRole::CompletionFeedback,
    );
    log::info!(
        "[toast] completion preview presented phase={} kind={}",
        preview.phase,
        preview.kind
    );
}

fn focused_kiri_monitor(app: &AppHandle) -> Option<Monitor> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label != "toast" && label != "ripple" && label != "keys" && label != "confirm")
        .find_map(|(_, window)| {
            window
                .is_focused()
                .ok()
                .filter(|focused| *focused)
                .and_then(|_| window.current_monitor().ok().flatten())
        })
}

fn position_completion_toast(window: &WebviewWindow, monitor: &Monitor, height: f64) {
    let work_area = monitor.work_area();
    let position = toast_position(work_area.position, work_area.size, monitor.scale_factor());

    // Position first so the following logical size is resolved using the
    // destination display's scale factor on mixed-DPI setups.
    let _ = window.set_position(position);
    let _ = window.set_size(LogicalSize::new(360.0, height));
}

/// Top-center toast position in physical desktop coordinates. Including the
/// work-area origin keeps the toast on secondary displays (including displays
/// arranged left/above the primary), and using the destination scale keeps a
/// 360pt toast centered on Retina/mixed-DPI screens.
fn toast_position(
    work_area_position: PhysicalPosition<i32>,
    work_area_size: PhysicalSize<u32>,
    scale: f64,
) -> PhysicalPosition<i32> {
    let toast_width = (360.0 * scale).round() as i64;
    let available_width = i64::from(work_area_size.width);
    let centered_offset = ((available_width - toast_width) / 2).max(0);
    let x = i64::from(work_area_position.x) + centered_offset;
    let y = i64::from(work_area_position.y) + (20.0 * scale).round() as i64;
    PhysicalPosition::new(x as i32, y as i32)
}

/// Minimal percent-encoding for query values (notice titles/symbols are
/// ASCII words and dots; spaces and a few characters need escaping).
fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' => out.push(byte as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn emit_error(app: &AppHandle, message: String, recovery: Option<RecoveryAction>) {
    // Persist every error to a log file so repeated failures are recorded
    // even when the UI stops re-prompting (see dedupe below).
    append_error_log(&message, recovery);

    // Show most error messages at most once per launch. A portal denial may
    // need the explicit Request Access action again after the user retries a
    // capture, so keep that recovery banner available.
    let first_occurrence = mark_error_seen(&message);
    #[cfg(target_os = "linux")]
    let explicit_portal_retry = recovery == Some(RecoveryAction::AuthorizeScreenshot);
    #[cfg(not(target_os = "linux"))]
    let explicit_portal_retry = false;
    if !first_occurrence && !explicit_portal_retry {
        log::info!("[error] suppressed duplicate banner: {message}");
        return;
    }

    let recovery = recovery.map(|action| match action {
        RecoveryAction::OpenSettings => "openSettings",
        RecoveryAction::QuitKiri => "quitKiri",
        RecoveryAction::OpenInputMonitoringSettings => "openInputMonitoringSettings",
        RecoveryAction::OpenMicrophoneSettings => "openMicrophoneSettings",
        #[cfg(target_os = "linux")]
        RecoveryAction::AuthorizeScreenshot => "authorizeScreenshot",
    });
    let _ = app.emit(
        "error",
        ErrorDto {
            message,
            recovery: recovery.map(String::from),
        },
    );
}

// ---------------------------------------------------------------------------
// Error deduplication + persistent log
// ---------------------------------------------------------------------------

static SEEN_ERRORS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();

fn seen_errors() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    SEEN_ERRORS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// Returns true if this message has not been shown yet this launch.
fn mark_error_seen(message: &str) -> bool {
    seen_errors().lock().unwrap().insert(message.to_string())
}

/// Appends `[timestamp] message (recovery)` to the per-user error log at
/// `~/Library/Logs/com.pleaseguideme.app/errors.log` (or the equivalent platform
/// log dir). Failures are never silently dropped: even deduped repeats are
/// recorded here for later inspection.
fn append_error_log(message: &str, recovery: Option<RecoveryAction>) {
    let Some(log_dir) = log_dir() else {
        return;
    };
    if let Err(error) = std::fs::create_dir_all(&log_dir) {
        log::warn!("[error] could not create log directory {log_dir:?}: {error}");
        return;
    }
    let path = log_dir.join("errors.log");
    let recovery = match recovery {
        Some(RecoveryAction::OpenSettings) => " [openSettings]",
        Some(RecoveryAction::QuitKiri) => " [quitKiri]",
        Some(RecoveryAction::OpenInputMonitoringSettings) => " [openInputMonitoringSettings]",
        Some(RecoveryAction::OpenMicrophoneSettings) => " [openMicrophoneSettings]",
        #[cfg(target_os = "linux")]
        Some(RecoveryAction::AuthorizeScreenshot) => " [authorizeScreenshot]",
        None => "",
    };
    use std::io::Write;
    let line = format!("{} {}{}\n", now_rfc3339(), message, recovery);
    let mut file = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) => {
            log::warn!("[error] could not write {path:?}: {error}");
            return;
        }
    };
    if let Err(error) = file.write_all(line.as_bytes()) {
        log::warn!("[error] could not append to {path:?}: {error}");
    }
}

pub(crate) fn log_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|home| home.join("Library/Logs/com.pleaseguideme.app"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        dirs::data_local_dir().map(|dir| dir.join("kiri/logs"))
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn emit_library_changed(app: &AppHandle) {
    let _ = app.emit("library-changed", ());
}

pub fn emit_asset_content_changed(app: &AppHandle, asset_id: &uuid::Uuid) {
    let _ = app.emit("asset-content-changed", asset_id.to_string());
}

pub fn recording_state(state: &RecordingFlow) -> RecordingStateDto {
    let elapsed = state.elapsed_before_segment
        + state
            .started_at
            .map(|start| start.elapsed().as_secs_f64())
            .unwrap_or(0.0);
    RecordingStateDto {
        is_starting: state.is_starting,
        is_recording: state.is_recording,
        is_paused: state.is_paused,
        is_transitioning: state.is_transitioning,
        is_finalizing: state.is_finalizing,
        elapsed,
        elapsed_label: crate::core::policy::RecordingPolicy::elapsed_label(elapsed),
    }
}

pub fn emit_recording_state(app: &AppHandle, state: &RecordingFlow) {
    crate::shortcut_settings::update_recording_scope(app, state.shortcuts_active());
    crate::shortcut_settings::update_annotation_scope(app,
        state.ink.ready() && state.is_recording && !state.is_paused
            && !state.is_transitioning && !state.is_finalizing);
    let _ = app.emit("recording-state", recording_state(state));
    #[cfg(target_os = "linux")]
    crate::sync_linux_recording_tray(app, state);
}

/// Access the recording options preference storage.
pub fn recording_options_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("recording-options.json")
}

pub fn load_recording_options(app: &AppHandle) -> RecordingOptions {
    let path = recording_options_path(app);
    std::fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice::<RecordingOptions>(&data).ok())
        .unwrap_or_default()
        .preferences()
}

pub fn save_recording_options(
    app: &AppHandle,
    options: &RecordingOptions,
) -> std::io::Result<()> {
    save_preference_at(&recording_options_path(app), &options.preferences())
}

/// Access the GIF quality preference storage.
pub fn gif_quality_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("gif-quality.json")
}

/// An unreadable or unknown preference keeps the historical GIF export.
pub fn load_gif_quality(app: &AppHandle) -> GifQuality {
    std::fs::read(gif_quality_path(app))
        .ok()
        .and_then(|data| serde_json::from_slice::<GifQuality>(&data).ok())
        .unwrap_or_default()
}

pub fn save_gif_quality(app: &AppHandle, quality: GifQuality) -> std::io::Result<()> {
    save_preference_at(&gif_quality_path(app), &quality)
}

// Annotation appearance is shared by the capture overlay and editor. Keep it
// in the native config directory because Tauri WebViews do not share reliable
// localStorage across windows.
pub fn annotation_appearance_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("annotation-appearance.json")
}

pub fn load_annotation_appearance(app: &AppHandle) -> AnnotationAppearance {
    std::fs::read(annotation_appearance_path(app))
        .ok()
        .and_then(|data| serde_json::from_slice::<AnnotationAppearance>(&data).ok())
        .unwrap_or_default()
        .normalized()
}

pub fn save_annotation_appearance(
    app: &AppHandle,
    appearance: &AnnotationAppearance,
) -> std::io::Result<()> {
    save_preference_at(&annotation_appearance_path(app), &appearance.normalized())
}

// ---------------------------------------------------------------------------
// Language preference (persisted in the app config dir so the choice
// survives relaunches and is shared across all windows/webviews — the
// WebView's localStorage is per-window and unreliable in Tauri).
// ---------------------------------------------------------------------------

fn language_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("language.json")
}

/// Returns the persisted language (one of the seven supported codes) or empty string when
/// the user has never picked one (then the system locale applies).
pub fn load_language(app: &AppHandle) -> String {
    let path = language_path(app);
    std::fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice::<String>(&data).ok())
        .filter(|lang| crate::core::locale::is_language(lang))
        .unwrap_or_default()
}

pub fn save_language(app: &AppHandle, language: &str) -> std::io::Result<()> {
    save_preference_at(&language_path(app), language)
}

// Publish a complete file so a failed write cannot truncate the last saved
// preference, and concurrent readers never observe partial JSON.
pub(crate) fn save_preference_at(
    path: &std::path::Path,
    value: &(impl Serialize + ?Sized),
) -> std::io::Result<()> {
    use std::io::Write;

    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing preference directory"))?;
    std::fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut staged, value).map_err(std::io::Error::other)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    #[cfg(unix)]
    if let Ok(directory) = std::fs::File::open(parent) {
        let _ = directory.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests;
