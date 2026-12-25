//! 指路球（guide）：点一下软件里的按钮，用大白话讲清楚它是什么、怎么用。
//!
//! The domain owns its ball/card windows, capture hand-off, speech playback and the
//! knowledge/platform registry. Product-level window lifecycle and the screenshot engine stay in
//! please-guide-me core.

use std::process::Child;
use std::sync::{Arc, Mutex};

use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::commands::RectDto;
use crate::core::key_combo::{format_key_combo, KeyPlatform, KeyStroke};
use crate::platform::{self, ApplicationContext, KeyMonitorHandle, TransientWindowRole};
use crate::state::CaptureMode;

mod knowledge;
mod speech;
mod window;

pub(crate) use knowledge::GuideResultDto;
use knowledge::{match_result, resolve_platform};
use speech::*;
pub use window::*;

pub(crate) use knowledge::capture_hint_for_context;

pub(crate) fn capture_hint_for_state(state: &GuideState) -> Option<String> {
    let target = state.target.lock().ok()?.clone();
    capture_hint_for_context(target.as_ref())
}

const CARD_WIDTH: f64 = 388.0;
const CARD_HEIGHT: f64 = 560.0;
const BALL_SIZE: f64 = 80.0;
const HIT_PADDING: f64 = 6.0;
const BALL_MENU_ARM_GUIDE: &str = "guide-ball-arm-guide";
const BALL_MENU_CANCEL_ARMED: &str = "guide-ball-cancel-armed";
const BALL_MENU_CAPTURE_SCREENSHOT: &str = "guide-ball-capture-screenshot";
const BALL_MENU_CAPTURE_OCR: &str = "guide-ball-capture-ocr";
const BALL_MENU_CAPTURE_RECORD: &str = "guide-ball-capture-record";
const BALL_MENU_OPEN_LIBRARY: &str = "guide-ball-open-library";
const BALL_MENU_HIDE_BALL: &str = "guide-ball-hide";

#[derive(Default)]
pub struct GuideState {
    result: Mutex<Option<GuideResultDto>>,
    speech: Mutex<Option<Child>>,
    hit_rects: Mutex<Vec<RectDto>>,
    origin: Mutex<Option<(u32, Option<String>)>>,
    /// First click arms Guide without freezing the screen; the next click
    /// (or a card rescan) enters capture after recording the target application.
    armed: Mutex<bool>,
    /// Frontmost application and window at the moment the screen was frozen.
    target: Mutex<Option<ApplicationContext>>,
    /// Best-effort global Escape listener while armed.
    escape_monitor: Mutex<Option<Box<dyn KeyMonitorHandle + Send>>>,
    /// Set once the user drags the card; cleared only when the app restarts.
    manual_position: Mutex<Option<(f64, f64)>>,
    /// Set once the user drags the floating ball; cleared only when the app restarts.
    ball_position: Mutex<Option<(f64, f64)>>,
    /// Last height reported by the card renderer so default placement sits snugly above the ball.
    card_height: Mutex<Option<f64>>,
}


fn emit_armed(app: &AppHandle, armed: bool) {
    let _ = app.emit_to("guide-ball", "guide-armed", armed);
}

pub(crate) fn hide_card_for_capture(app: &AppHandle) {
    stop_speech_internal(&app.state::<GuideState>());
    if let Some(card) = app.get_webview_window("guide-card") {
        let _ = card.hide();
        // Flush the hide before the display freeze so the card never gets baked into the frozen backdrop.
        if card.is_visible().unwrap_or(false) {
            log::warn!("[guide] card is still visible after hide request");
        }
    }
}

/// Arm or disarm the two-step capture. Arming hides any card and installs a
/// best-effort global Escape listener; disarming tears that listener down.
fn set_armed(app: &AppHandle, armed: bool) -> Result<bool, String> {
    let previous = {
        let state = app.state::<GuideState>();
        let mut guard = state
            .armed
            .lock()
            .map_err(|_| "Guide 待命状态不可用".to_string())?;
        let previous = *guard;
        *guard = armed;
        previous
    };
    if previous == armed {
        if !armed {
            let stale = app
                .state::<GuideState>()
                .escape_monitor
                .lock()
                .ok()
                .and_then(|mut monitor| monitor.take());
            drop(stale);
        }
        emit_armed(app, armed);
        return Ok(armed);
    }

    let old_monitor = if !armed {
        app.state::<GuideState>()
            .escape_monitor
            .lock()
            .ok()
            .and_then(|mut monitor| monitor.take())
    } else {
        None
    };
    drop(old_monitor);

    if armed {
        hide_card_for_capture(app);
        let app_for_escape = app.clone();
        let callback: Arc<dyn Fn(KeyStroke) + Send + Sync> = Arc::new(move |stroke| {
            if format_key_combo(&stroke, KeyPlatform::current()) == "Esc" {
                if let Err(error) = set_armed(&app_for_escape, false) {
                    log::warn!("[guide] failed to cancel armed state: {error}");
                }
            }
        });
        match platform::start_key_monitor(callback) {
            Ok(monitor) => {
                let still_armed = app
                    .state::<GuideState>()
                    .armed
                    .lock()
                    .map(|armed| *armed)
                    .unwrap_or(false);
                if still_armed {
                    if let Ok(mut guard) = app.state::<GuideState>().escape_monitor.lock() {
                        *guard = Some(monitor);
                    }
                } else {
                    drop(monitor);
                }
            }
            Err(error) => {
                // Escape is a convenience; right-click still cancels when the
                // global monitor is unavailable.
                log::warn!("[guide] armed Escape monitor unavailable: {error}");
            }
        }
    }

    emit_armed(app, armed);
    log::info!("[guide] armed={armed}");
    Ok(armed)
}

fn freeze_and_start_capture(app: &AppHandle) -> Result<(), String> {
    let _ = set_armed(app, false);
    hide_card_for_capture(app);
    #[cfg(target_os = "linux")]
    {
        return Err("Guide 目前仅支持 macOS 和 Windows".to_string());
    }
    #[cfg(not(target_os = "linux"))]
    {
        let context = platform::frontmost_application_context();
        if let Some(context) = context.as_ref() {
            log::info!(
                "[guide] target app pid={} name={:?} app_id={:?} window={:?}",
                context.pid,
                context.name,
                context.bundle_id,
                context.window_title
            );
        } else {
            log::warn!("[guide] no frontmost application context at freeze");
        }
        let origin = context
            .as_ref()
            .map(|context| (context.pid, context.name.clone()))
            .or_else(|| {
                app.state::<GuideState>()
                    .origin
                    .lock()
                    .ok()
                    .and_then(|origin| origin.clone())
            });
        {
            let state = app.state::<GuideState>();
            let mut target = state
                .target
                .lock()
                .map_err(|_| "Guide 目标软件状态不可用".to_string())?;
            *target = context;
        }
        match crate::commands::start_capture_with_mode(app.clone(), CaptureMode::Guide, origin)
        {
            Ok(_) => Ok(()),
            Err(error) => {
                if app.get_webview_window("guide-card").is_some() {
                    platform::show_window_without_activation(
                        app,
                        "guide-card",
                        TransientWindowRole::CompletionFeedback,
                    );
                }
                Err(error)
            }
        }
    }
}


#[tauri::command]
pub fn guide_show_result(
    window: WebviewWindow,
    app: AppHandle,
    text: String,
    _selection: RectDto,
) -> Result<(), String> {
    if window.label() != "overlay" {
        return Err("Guide 只能从选区窗口调用".to_string());
    }
    let target = {
        let state = app.state::<GuideState>();
        let value = state
            .target
            .lock()
            .map_err(|_| "Guide 目标软件状态不可用".to_string())?
            .clone();
        value
    };
    let (platform, adapter) = resolve_platform(target.as_ref())?;
    log::info!(
        "[guide] result platform known={} id={:?} app={:?} app_id={:?} title={:?} matched_by={:?}",
        platform.known,
        platform.id,
        platform.app_name,
        platform.app_id,
        platform.window_title,
        platform.matched_by
    );
    let result = match_result(&text, &platform, adapter.as_ref())?;
    {
        let state = app.state::<GuideState>();
        *state
            .result
            .lock()
            .map_err(|_| "Guide 状态不可用".to_string())? = Some(result.clone());
    }
    create_or_update_card(&app, &result)
}

#[tauri::command]
pub fn guide_current_result(state: State<GuideState>) -> Option<GuideResultDto> {
    state.result.lock().ok().and_then(|result| result.clone())
}

/// Snapshot the app that is frontmost before the floating ball takes a click.
/// Restoring this app after capture keeps please-guide-me's library from popping forward.
#[tauri::command]
pub fn guide_remember_origin(app: AppHandle) -> Result<(), String> {
    let Some(origin) = platform::frontmost_application() else {
        return Ok(());
    };
    log::info!("[guide] remembered origin pid={} name={:?}", origin.0, origin.1);
    let state = app.state::<GuideState>();
    let mut guard = state
        .origin
        .lock()
        .map_err(|_| "Guide 来源应用状态不可用".to_string())?;
    *guard = Some(origin);
    Ok(())
}

/// Cards stay click-through by default; the frontend reports the rectangles
/// of its own interactive controls so only those small hit areas accept clicks.
#[tauri::command]
pub fn guide_set_card_hit_rects(
    window: WebviewWindow,
    state: State<GuideState>,
    rects: Vec<RectDto>,
) -> Result<(), String> {
    if window.label() != "guide-card" {
        return Ok(());
    }
    let mut guard = state
        .hit_rects
        .lock()
        .map_err(|_| "Guide 按钮区域状态不可用".to_string())?;
    *guard = rects;
    Ok(())
}

#[tauri::command]
pub fn guide_sync_card_hit_test(
    app: AppHandle,
    window: WebviewWindow,
    state: State<GuideState>,
) -> Result<bool, String> {
    if window.label() != "guide-card" {
        return Ok(false);
    }
    let scale = window.scale_factor().map_err(|error| error.to_string())?;
    let origin = window
        .outer_position()
        .map_err(|error| error.to_string())?;
    let cursor = app
        .cursor_position()
        .map_err(|error| error.to_string())?;
    let rel_x = (cursor.x - origin.x as f64) / scale;
    let rel_y = (cursor.y - origin.y as f64) / scale;
    let inside = {
        let rects = state
            .hit_rects
            .lock()
            .map_err(|_| "Guide 按钮区域状态不可用".to_string())?;
        rects.iter().any(|rect| {
            rel_x >= rect.x - HIT_PADDING
                && rel_x <= rect.x + rect.width + HIT_PADDING
                && rel_y >= rect.y - HIT_PADDING
                && rel_y <= rect.y + rect.height + HIT_PADDING
        })
    };
    set_card_click_through(&window, !inside);
    Ok(inside)
}

/// Persist the ball's top-left position after the user drags it, clamp it to
/// the display, and keep an auto-placed card sitting above the ball.
#[tauri::command]
pub fn guide_remember_ball_position(
    app: AppHandle,
    window: WebviewWindow,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if window.label() != "guide-ball" {
        return Ok(());
    }
    if !x.is_finite() || !y.is_finite() {
        return Err("Guide 悬浮球位置无效".to_string());
    }
    let (origin_x, origin_y, display_w, display_h, _) = primary_display_bounds(&app)?;
    let min_x = origin_x + 8.0;
    let min_y = origin_y + 8.0;
    let max_x = (origin_x + display_w - BALL_SIZE - 8.0).max(min_x);
    let max_y = (origin_y + display_h - BALL_SIZE - 8.0).max(min_y);
    let x = x.clamp(min_x, max_x);
    let y = y.clamp(min_y, max_y);
    {
        let state = app.state::<GuideState>();
        let mut guard = state
            .ball_position
            .lock()
            .map_err(|_| "Guide 悬浮球位置状态不可用".to_string())?;
        *guard = Some((x, y));
    }
    window
        .set_position(LogicalPosition::new(x, y))
        .map_err(|error| error.to_string())?;
    log::info!("[guide] remembered ball position x={x:.1} y={y:.1}");
    if let Some(card) = app.get_webview_window("guide-card") {
        let card_has_manual_position = app
            .state::<GuideState>()
            .manual_position
            .lock()
            .ok()
            .is_some_and(|position| position.is_some());
        if card.is_visible().unwrap_or(false) && !card_has_manual_position {
            let _ = position_card(&card, &app);
        }
    }
    Ok(())
}
/// Persist the card's top-left position after the user drags the header bar.
#[tauri::command]
pub fn guide_remember_card_position(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "guide-card" {
        return Ok(());
    }
    let scale = window.scale_factor().map_err(|error| error.to_string())?;
    let position = window
        .outer_position()
        .map_err(|error| error.to_string())?;
    let x = position.x as f64 / scale;
    let y = position.y as f64 / scale;
    {
        let state = app.state::<GuideState>();
        let mut guard = state
            .manual_position
            .lock()
            .map_err(|_| "Guide 位置状态不可用".to_string())?;
        *guard = Some((x, y));
    }
    log::info!("[guide] remembered card position x={x:.1} y={y:.1}");
    Ok(())
}

/// The renderer reports its measured height after resizing; before the user
/// drags the card, keep the bottom edge anchored just above the floating ball.
#[tauri::command]
pub fn guide_sync_card_height(
    app: AppHandle,
    window: WebviewWindow,
    height: f64,
) -> Result<(), String> {
    if window.label() != "guide-card" || !height.is_finite() {
        return Ok(());
    }
    let height = height.clamp(220.0, 760.0);
    let has_manual_position = {
        let state = app.state::<GuideState>();
        *state
            .card_height
            .lock()
            .map_err(|_| "Guide 卡片高度状态不可用".to_string())? = Some(height);
        state
            .manual_position
            .lock()
            .ok()
            .is_some_and(|position| position.is_some())
    };
    if has_manual_position {
        return Ok(());
    }
    position_card(&window, &app)
}

#[tauri::command]
pub fn guide_speak(app: AppHandle, text: String) -> Result<(), String> {
    speech::speak(&app, text)
}

#[tauri::command]
pub fn guide_stop_speaking(app: AppHandle) {
    stop_speech_internal(&app.state::<GuideState>());
}

#[tauri::command]
pub fn guide_close_card(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "guide-card" {
        return Ok(());
    }
    stop_speech_internal(&app.state::<GuideState>());
    window.close().map_err(|error| error.to_string())
}

