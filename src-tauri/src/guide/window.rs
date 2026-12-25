//! Floating ball and result card windows: creation, placement and hit testing support.

use super::*;

fn card_height(app: &AppHandle) -> f64 {
    app.state::<GuideState>()
        .card_height
        .lock()
        .ok()
        .and_then(|height| *height)
        .unwrap_or(CARD_HEIGHT)
        .clamp(220.0, 760.0)
}

/// Logical bounds and backing scale of the display that owns the floating ball.
pub(super) fn primary_display_bounds(app: &AppHandle) -> Result<(f64, f64, f64, f64, f64), String> {
    match app
        .primary_monitor()
        .map_err(|error| error.to_string())?
    {
        Some(monitor) => {
            let scale = monitor.scale_factor().max(f64::EPSILON);
            let x = monitor.position().x as f64 / scale;
            let y = monitor.position().y as f64 / scale;
            let width = monitor.size().width as f64 / scale;
            let height = monitor.size().height as f64 / scale;
            Ok((x, y, width, height, scale))
        }
        None => Ok((0.0, 0.0, 1440.0, 900.0, 1.0)),
    }
}

pub(super) fn set_card_click_through(card: &WebviewWindow, ignore: bool) {
    #[cfg(not(target_os = "linux"))]
    let _ = card.set_ignore_cursor_events(ignore);
    #[cfg(target_os = "linux")]
    let _ = (card, ignore);
}

pub(super) fn clear_card_hit_rects(app: &AppHandle) {
    if let Ok(mut rects) = app.state::<GuideState>().hit_rects.lock() {
        rects.clear();
    }
    if let Some(card) = app.get_webview_window("guide-card") {
        set_card_click_through(&card, true);
    }
}

pub(super) fn place_ball(app: &AppHandle) -> Result<(), String> {
    let Some(ball) = app.get_webview_window("guide-ball") else {
        return Ok(());
    };
    let (origin_x, origin_y, display_w, display_h, _) = primary_display_bounds(app)?;
    let margin = 18.0;
    let bottom_margin = 96.0;
    let default_x = (origin_x + display_w - BALL_SIZE - margin).max(origin_x);
    let default_y = (origin_y + display_h - BALL_SIZE - bottom_margin).max(origin_y);
    let min_x = origin_x + 8.0;
    let min_y = origin_y + 8.0;
    let max_x = (origin_x + display_w - BALL_SIZE - 8.0).max(min_x);
    let max_y = (origin_y + display_h - BALL_SIZE - 8.0).max(min_y);
    let manual = app
        .state::<GuideState>()
        .ball_position
        .lock()
        .ok()
        .and_then(|position| *position);
    let (x, y) = match manual {
        Some((manual_x, manual_y)) if manual_x.is_finite() && manual_y.is_finite() => (
            manual_x.clamp(min_x, max_x),
            manual_y.clamp(min_y, max_y),
        ),
        _ => (default_x, default_y),
    };
    ball.set_position(LogicalPosition::new(x, y))
        .map_err(|error| error.to_string())?;
    Ok(())
}

// Keep every row the same visual width: four Chinese characters, so the native
// menu reads as one calm, aligned list instead of ragged command lengths.
const BALL_MENU_LABEL_ARM_GUIDE: &str = "开始指路";
const BALL_MENU_LABEL_CANCEL_ARMED: &str = "取消待命";
const BALL_MENU_LABEL_SCREENSHOT: &str = "屏幕截图";
const BALL_MENU_LABEL_OCR: &str = "文字识别";
const BALL_MENU_LABEL_RECORD: &str = "屏幕录制";
const BALL_MENU_LABEL_OPEN_LIBRARY: &str = "打开面板";
const BALL_MENU_LABEL_HIDE_BALL: &str = "暂时隐藏";

// Native popup menus open at the requested top-left point. The macOS menu is
// six standard rows plus two separators tall (~166pt including padding); its
// bottom edge lands just above the 80pt ball window. Horizontally the short
// four-character labels yield an ~83pt menu on macOS, so x≈0 centers it over
// the 60pt circle (which sits 10pt inside the 80pt window). Windows/Linux
// menus are wider, so shift left to keep their right edge near the ball.
#[cfg(target_os = "macos")]
const BALL_MENU_X: f64 = -2.0;
#[cfg(not(target_os = "macos"))]
const BALL_MENU_X: f64 = -48.0;
const BALL_MENU_ABOVE_BALL_Y: f64 = -178.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BallMenuAction {
    ArmGuide,
    CancelArmed,
    CaptureScreenshot,
    CaptureOcr,
    CaptureRecord,
    OpenLibrary,
    HideBall,
}

fn ball_menu_action(id: &str) -> Option<BallMenuAction> {
    match id {
        BALL_MENU_ARM_GUIDE => Some(BallMenuAction::ArmGuide),
        BALL_MENU_CANCEL_ARMED => Some(BallMenuAction::CancelArmed),
        BALL_MENU_CAPTURE_SCREENSHOT => Some(BallMenuAction::CaptureScreenshot),
        BALL_MENU_CAPTURE_OCR => Some(BallMenuAction::CaptureOcr),
        BALL_MENU_CAPTURE_RECORD => Some(BallMenuAction::CaptureRecord),
        BALL_MENU_OPEN_LIBRARY => Some(BallMenuAction::OpenLibrary),
        BALL_MENU_HIDE_BALL => Some(BallMenuAction::HideBall),
        _ => None,
    }
}

fn start_capture_from_ball_menu(app: &AppHandle, mode: CaptureMode) {
    if let Err(error) = set_armed(app, false) {
        log::warn!("[guide] disarm before capture failed: {error}");
    }
    crate::schedule_capture_mode(app, "guide-ball-menu", mode);
}

pub(super) fn create_ball_window(app: &AppHandle) -> Result<(), String> {
    let policy = TransientWindowRole::CompletionFeedback;
    let window = WebviewWindowBuilder::new(
        app,
        "guide-ball",
        WebviewUrl::App("index.html?window=guide-ball".into()),
    )
    .title("指路球 Guide")
    .inner_size(BALL_SIZE, BALL_SIZE)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .accept_first_mouse(true)
    .visible(false)
    .build()
    .map_err(|error| format!("Could not create Guide ball: {error}"))?;
    window.on_menu_event(|window, event| {
        let Some(action) = ball_menu_action(event.id().as_ref()) else {
            return;
        };
        match action {
            BallMenuAction::ArmGuide => {
                if let Err(error) = set_armed(window.app_handle(), true) {
                    log::error!("[guide] arm failed: {error}");
                }
            }
            BallMenuAction::CancelArmed => {
                if let Err(error) = set_armed(window.app_handle(), false) {
                    log::error!("[guide] cancel armed failed: {error}");
                }
            }
            BallMenuAction::CaptureScreenshot => {
                start_capture_from_ball_menu(window.app_handle(), CaptureMode::Screenshot);
            }
            BallMenuAction::CaptureOcr => {
                start_capture_from_ball_menu(window.app_handle(), CaptureMode::Ocr);
            }
            BallMenuAction::CaptureRecord => {
                start_capture_from_ball_menu(window.app_handle(), CaptureMode::Record);
            }
            BallMenuAction::OpenLibrary => {
                let _ = set_armed(window.app_handle(), false);
                if let Err(error) =
                    crate::show_library_window(window.app_handle(), "guide-ball-menu")
                {
                    log::error!("[guide] control panel open failed: {error}");
                }
            }
            BallMenuAction::HideBall => {
                let _ = set_armed(window.app_handle(), false);
                if let Err(error) = window.hide() {
                    log::error!("[guide] hide ball failed: {error}");
                }
            }
        }
    });
    platform::configure_transient_window(&window, policy);
    platform::set_window_capture_excluded(app, "guide-ball", true);
    place_ball(app)?;
    platform::show_window_without_activation(app, "guide-ball", policy);
    Ok(())
}

pub fn ensure_ball_window(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window("guide-ball").is_some() {
        return Ok(());
    }
    create_ball_window(app)
}

#[tauri::command]
pub fn guide_show_ball(app: AppHandle) -> Result<(), String> {
    if app.get_webview_window("guide-ball").is_none() {
        create_ball_window(&app)?;
        return Ok(());
    }
    place_ball(&app)?;
    platform::show_window_without_activation(&app, "guide-ball", TransientWindowRole::CompletionFeedback);
    Ok(())
}

/// Restore the floating ball after a screenshot/recording hides it for capture.
/// The ball is normally shown natively without activation, so a plain Tauri
/// `show()` can leave it off the current Space or without its transient policy.
pub(crate) fn show_ball_for_restore(app: &AppHandle) {
    if app.get_webview_window("guide-ball").is_none() {
        if let Err(error) = create_ball_window(app) {
            log::warn!("[guide] recreate ball after capture failed: {error}");
        }
        return;
    }
    if let Err(error) = place_ball(app) {
        log::warn!("[guide] place ball after capture failed: {error}");
    }
    #[cfg(windows)]
    if let Some(ball) = app.get_webview_window("guide-ball") {
        match ball.show().and_then(|()| ball.is_visible()) {
            Ok(true) => {}
            Ok(false) => log::warn!("[guide] ball remained hidden after capture"),
            Err(error) => log::warn!("[guide] ball restore failed after capture: {error}"),
        }
    }
    #[cfg(not(windows))]
    platform::show_window_without_activation(
        app,
        "guide-ball",
        TransientWindowRole::CompletionFeedback,
    );
}

/// Restore a result card that was visible before a screenshot/recording capture.
pub(crate) fn show_card_for_restore(app: &AppHandle) {
    #[cfg(windows)]
    if let Some(card) = app.get_webview_window("guide-card") {
        let _ = card.show().and_then(|()| card.is_visible());
    }
    #[cfg(not(windows))]
    {
        if app.get_webview_window("guide-card").is_none() {
            return;
        }
        platform::show_window_without_activation(
            app,
            "guide-card",
            TransientWindowRole::CompletionFeedback,
        );
    }
}

#[tauri::command]
pub fn guide_hide_ball(app: AppHandle) -> Result<(), String> {
    let _ = set_armed(&app, false);
    if let Some(ball) = app.get_webview_window("guide-ball") {
        ball.hide().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn guide_show_ball_menu(app: AppHandle) -> Result<(), String> {
    let Some(ball) = app.get_webview_window("guide-ball") else {
        return Ok(());
    };
    let armed = app
        .state::<GuideState>()
        .armed
        .lock()
        .map(|armed| *armed)
        .unwrap_or(false);
    let (guide_id, guide_label) = if armed {
        (BALL_MENU_CANCEL_ARMED, BALL_MENU_LABEL_CANCEL_ARMED)
    } else {
        (BALL_MENU_ARM_GUIDE, BALL_MENU_LABEL_ARM_GUIDE)
    };
    let guide_item = MenuItem::with_id(&app, guide_id, guide_label, true, None::<&str>)
        .map_err(|error| error.to_string())?;
    let screenshot =
        MenuItem::with_id(&app, BALL_MENU_CAPTURE_SCREENSHOT, BALL_MENU_LABEL_SCREENSHOT, true, None::<&str>)
            .map_err(|error| error.to_string())?;
    let ocr = MenuItem::with_id(&app, BALL_MENU_CAPTURE_OCR, BALL_MENU_LABEL_OCR, true, None::<&str>)
        .map_err(|error| error.to_string())?;
    let record =
        MenuItem::with_id(&app, BALL_MENU_CAPTURE_RECORD, BALL_MENU_LABEL_RECORD, true, None::<&str>)
            .map_err(|error| error.to_string())?;
    let open_library =
        MenuItem::with_id(&app, BALL_MENU_OPEN_LIBRARY, BALL_MENU_LABEL_OPEN_LIBRARY, true, None::<&str>)
            .map_err(|error| error.to_string())?;
    let hide_ball =
        MenuItem::with_id(&app, BALL_MENU_HIDE_BALL, BALL_MENU_LABEL_HIDE_BALL, true, None::<&str>)
            .map_err(|error| error.to_string())?;
    let separator_capture = PredefinedMenuItem::separator(&app).map_err(|error| error.to_string())?;
    let separator_panel = PredefinedMenuItem::separator(&app).map_err(|error| error.to_string())?;
    let menu = Menu::with_items(
        &app,
        &[
            &guide_item,
            &separator_capture,
            &screenshot,
            &ocr,
            &record,
            &separator_panel,
            &open_library,
            &hide_ball,
        ],
    )
    .map_err(|error| error.to_string())?;
    // Open above the ball instead of at the pointer, otherwise the menu covers
    // the ball itself. Position is relative to the ball window's top-left corner.
    let menu_position = LogicalPosition::new(BALL_MENU_X, BALL_MENU_ABOVE_BALL_Y);
    platform::set_window_below_popup_menu(&ball, true);
    let result = ball
        .popup_menu_at(&menu, menu_position)
        .map_err(|error| error.to_string());
    platform::set_window_below_popup_menu(&ball, false);
    result
}

/// A tap on the floating ball arms first; the next tap freezes the screen and
/// enters region selection. A drag never reaches this command.
#[tauri::command]
pub fn guide_ball_tap(app: AppHandle) -> Result<bool, String> {
    let armed = {
        let state = app.state::<GuideState>();
        let value = *state
            .armed
            .lock()
            .map_err(|_| "Guide 待命状态不可用".to_string())?;
        value
    };
    if armed {
        freeze_and_start_capture(&app)?;
        Ok(false)
    } else {
        set_armed(&app, true)
    }
}

#[tauri::command]
pub fn guide_is_armed(app: AppHandle) -> bool {
    app.state::<GuideState>()
        .armed
        .lock()
        .map(|armed| *armed)
        .unwrap_or(false)
}

/// Re-select from a visible card without another arming click: freeze the
/// current screen and re-read the target application immediately.
#[tauri::command]
pub fn guide_start_capture(app: AppHandle) -> Result<(), String> {
    freeze_and_start_capture(&app)
}

pub(super) fn default_card_origin(app: &AppHandle) -> Result<(f64, f64), String> {
    let (origin_x, origin_y, display_w, display_h, _) = primary_display_bounds(app)?;
    let (ball_x, ball_y) = app
        .get_webview_window("guide-ball")
        .and_then(|ball| {
            let scale = ball.scale_factor().ok()?;
            let position = ball.outer_position().ok()?;
            Some((position.x as f64 / scale, position.y as f64 / scale))
        })
        .unwrap_or_else(|| {
            (
                origin_x + (display_w - BALL_SIZE - 18.0).max(0.0),
                origin_y + (display_h - BALL_SIZE - 96.0).max(0.0),
            )
        });
    let height = card_height(app);
    let min_x = origin_x + 8.0;
    let min_y = origin_y + 8.0;
    let max_x = (origin_x + display_w - CARD_WIDTH - 8.0).max(min_x);
    let max_y = (origin_y + display_h - height - 8.0).max(min_y);
    // Default: right edges aligned with the ball, sitting just above it.
    let x = (ball_x + BALL_SIZE - CARD_WIDTH).clamp(min_x, max_x);
    let y = (ball_y - height - 12.0).clamp(min_y, max_y);
    Ok((x, y))
}

pub(super) fn position_card(card: &WebviewWindow, app: &AppHandle) -> Result<(), String> {
    let height = card_height(app);
    let (origin_x, origin_y, display_w, display_h, scale) = primary_display_bounds(app)?;
    let min_x = origin_x + 8.0;
    let min_y = origin_y + 8.0;
    let max_x = (origin_x + display_w - CARD_WIDTH - 8.0).max(min_x);
    let max_y = (origin_y + display_h - height - 8.0).max(min_y);
    let manual = app
        .state::<GuideState>()
        .manual_position
        .lock()
        .ok()
        .and_then(|position| *position);
    let (x, y) = match manual {
        Some((manual_x, manual_y)) if manual_x.is_finite() && manual_y.is_finite() => (
            manual_x.clamp(min_x, max_x),
            manual_y.clamp(min_y, max_y),
        ),
        _ => default_card_origin(app)?,
    };

    card.set_position(LogicalPosition::new(x, y))
        .map_err(|error| error.to_string())?;
    log::info!("[guide] card position x={x:.1} y={y:.1} height={height:.0}");
    platform::place_transient_window(
        card,
        crate::core::geometry::Rect {
            x,
            y,
            width: CARD_WIDTH,
            height,
        },
        scale,
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn reset_card_height(app: &AppHandle) {
    if let Ok(mut height) = app.state::<GuideState>().card_height.lock() {
        *height = None;
    }
}

pub(super) fn create_or_update_card(
    app: &AppHandle,
    result: &GuideResultDto,
) -> Result<(), String> {
    let policy = TransientWindowRole::CompletionFeedback;
    reset_card_height(app);
    if let Some(card) = app.get_webview_window("guide-card") {
        clear_card_hit_rects(app);
        let _ = card.set_size(LogicalSize::new(CARD_WIDTH, CARD_HEIGHT));
        position_card(&card, app)?;
        let _ = card.emit("guide-result", result);
        platform::show_window_without_activation(app, "guide-card", policy);
        return Ok(());
    }

    let card = WebviewWindowBuilder::new(
        app,
        "guide-card",
        WebviewUrl::App("index.html?window=guide-card".into()),
    )
    .title("指路球 Guide")
    .inner_size(CARD_WIDTH, CARD_HEIGHT)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .accept_first_mouse(true)
    .visible(false)
    .build()
    .map_err(|error| format!("Could not create Guide card: {error}"))?;
    platform::configure_transient_window(&card, policy);
    platform::set_window_capture_excluded(app, "guide-card", true);
    set_card_click_through(&card, true);
    position_card(&card, app)?;
    platform::show_window_without_activation(app, "guide-card", policy);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ball_menu_labels_share_one_visual_width() {
        for label in [
            BALL_MENU_LABEL_ARM_GUIDE,
            BALL_MENU_LABEL_CANCEL_ARMED,
            BALL_MENU_LABEL_SCREENSHOT,
            BALL_MENU_LABEL_OCR,
            BALL_MENU_LABEL_RECORD,
            BALL_MENU_LABEL_OPEN_LIBRARY,
            BALL_MENU_LABEL_HIDE_BALL,
        ] {
            assert_eq!(
                label.chars().count(),
                4,
                "{label} should read as four Chinese characters"
            );
        }
    }

    #[test]
    fn ball_menu_actions_cover_every_command_id() {
        assert_eq!(
            ball_menu_action(BALL_MENU_ARM_GUIDE),
            Some(BallMenuAction::ArmGuide)
        );
        assert_eq!(
            ball_menu_action(BALL_MENU_CANCEL_ARMED),
            Some(BallMenuAction::CancelArmed)
        );
        assert_eq!(
            ball_menu_action(BALL_MENU_CAPTURE_SCREENSHOT),
            Some(BallMenuAction::CaptureScreenshot)
        );
        assert_eq!(
            ball_menu_action(BALL_MENU_CAPTURE_OCR),
            Some(BallMenuAction::CaptureOcr)
        );
        assert_eq!(
            ball_menu_action(BALL_MENU_CAPTURE_RECORD),
            Some(BallMenuAction::CaptureRecord)
        );
        assert_eq!(
            ball_menu_action(BALL_MENU_OPEN_LIBRARY),
            Some(BallMenuAction::OpenLibrary)
        );
        assert_eq!(
            ball_menu_action(BALL_MENU_HIDE_BALL),
            Some(BallMenuAction::HideBall)
        );
        assert_eq!(ball_menu_action("guide-ball-unknown"), None);
    }
}

