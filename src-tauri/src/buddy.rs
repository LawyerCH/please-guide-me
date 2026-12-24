use std::process::Child;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::commands::RectDto;
use crate::core::key_combo::{format_key_combo, KeyPlatform, KeyStroke};
use crate::platform::{self, ApplicationContext, KeyMonitorHandle, TransientWindowRole};
use crate::state::CaptureMode;

const KNOWLEDGE: &str = include_str!("../buddy/workbuddy.json");
const PLATFORM_REGISTRY: &str = include_str!("../buddy/platforms.json");
const MATCH_THRESHOLD: f64 = 0.80;
const CARD_WIDTH: f64 = 388.0;
const CARD_HEIGHT: f64 = 560.0;
const BALL_SIZE: f64 = 80.0;
const HIT_PADDING: f64 = 6.0;
const BALL_MENU_CANCEL_ARMED: &str = "buddy-ball-cancel-armed";
const BALL_MENU_OPEN_LIBRARY: &str = "buddy-ball-open-library";
const BALL_MENU_HIDE_BALL: &str = "buddy-ball-hide";

#[derive(Deserialize)]
struct KnowledgeBase {
    entries: Vec<KnowledgeEntry>,
}

#[derive(Deserialize)]
struct PlatformRegistry {
    platforms: Vec<PlatformAdapter>,
}

#[derive(Deserialize, Clone)]
struct PlatformAdapter {
    id: String,
    name: String,
    #[serde(default)]
    bundle_ids: Vec<String>,
    #[serde(default)]
    exe_names: Vec<String>,
    #[serde(default)]
    app_names: Vec<String>,
    #[serde(default)]
    host_bundle_ids: Vec<String>,
    #[serde(default)]
    host_app_names: Vec<String>,
    #[serde(default)]
    window_title_contains: Vec<String>,
    knowledge: String,
}

#[derive(Deserialize, Clone)]
struct KnowledgeEntry {
    id: String,
    title: String,
    category: String,
    summary: String,
    steps: Vec<String>,
    example: String,
    tip: String,
    keywords: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BuddyEntryDto {
    id: String,
    title: String,
    category: String,
    summary: String,
    steps: Vec<String>,
    example: String,
    tip: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BuddyPlatformDto {
    pub known: bool,
    pub id: Option<String>,
    pub name: Option<String>,
    pub matched_by: Option<String>,
    pub app_name: Option<String>,
    pub app_id: Option<String>,
    pub window_title: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BuddyResultDto {
    pub found: bool,
    pub confidence: Option<u8>,
    pub entry: Option<BuddyEntryDto>,
    pub platform: BuddyPlatformDto,
    pub ocr_text: String,
    pub speech: String,
    pub source_note: String,
    pub matched_keyword: Option<String>,
}

#[derive(Default)]
pub struct BuddyState {
    result: Mutex<Option<BuddyResultDto>>,
    speech: Mutex<Option<Child>>,
    hit_rects: Mutex<Vec<RectDto>>,
    origin: Mutex<Option<(u32, Option<String>)>>,
    /// First click arms BuddyGuide without freezing the screen; the next click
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

fn card_height(app: &AppHandle) -> f64 {
    app.state::<BuddyState>()
        .card_height
        .lock()
        .ok()
        .and_then(|height| *height)
        .unwrap_or(CARD_HEIGHT)
        .clamp(220.0, 760.0)
}

/// Logical bounds and backing scale of the display that owns the floating ball.
fn primary_display_bounds(app: &AppHandle) -> Result<(f64, f64, f64, f64, f64), String> {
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

fn set_card_click_through(card: &WebviewWindow, ignore: bool) {
    #[cfg(not(target_os = "linux"))]
    let _ = card.set_ignore_cursor_events(ignore);
    #[cfg(target_os = "linux")]
    let _ = (card, ignore);
}

fn clear_card_hit_rects(app: &AppHandle) {
    if let Ok(mut rects) = app.state::<BuddyState>().hit_rects.lock() {
        rects.clear();
    }
    if let Some(card) = app.get_webview_window("buddy-card") {
        set_card_click_through(&card, true);
    }
}

#[cfg(test)]
fn load_knowledge() -> Result<KnowledgeBase, String> {
    serde_json::from_str(KNOWLEDGE).map_err(|error| format!("BuddyGuide 知识库格式错误：{error}"))
}

fn load_platforms() -> Result<PlatformRegistry, String> {
    serde_json::from_str(PLATFORM_REGISTRY)
        .map_err(|error| format!("BuddyGuide 平台适配器格式错误：{error}"))
}

fn knowledge_for_adapter(adapter: &PlatformAdapter) -> Result<KnowledgeBase, String> {
    let source = match adapter.knowledge.as_str() {
        "workbuddy.json" => KNOWLEDGE,
        other => {
            return Err(format!(
                "BuddyGuide 平台 {} 的知识库 {} 未内置",
                adapter.id, other
            ))
        }
    };
    serde_json::from_str(source)
        .map_err(|error| format!("BuddyGuide 知识库格式错误：{error}"))
}

fn eq_text(left: &str, right: &str) -> bool {
    left.trim().eq_ignore_ascii_case(right.trim())
}

fn contains_text(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut truncated: String = trimmed.chars().take(max_chars).collect();
    truncated.push('…');
    truncated
}

/// Resolve the frontmost application against the platform adapter registry.
/// Exact application identity always wins; window-title matching only applies
/// to known browser hosts (or when the platform exposes no application id).
fn resolve_platform(
    context: Option<&ApplicationContext>,
) -> Result<(BuddyPlatformDto, Option<PlatformAdapter>), String> {
    let registry = load_platforms()?;
    let Some(context) = context else {
        return Ok((
            BuddyPlatformDto {
                known: false,
                id: None,
                name: None,
                matched_by: None,
                app_name: None,
                app_id: None,
                window_title: None,
            },
            None,
        ));
    };
    let app_id = context.bundle_id.as_deref();
    let app_name = context.name.as_deref();
    let title = context.window_title.as_deref();

    let mut matched: Option<(&PlatformAdapter, &'static str)> = None;

    if let Some(app_id) = app_id {
        'identity: for adapter in &registry.platforms {
            for candidate in adapter.bundle_ids.iter().chain(adapter.exe_names.iter()) {
                if eq_text(app_id, candidate) {
                    matched = Some((adapter, "app_id"));
                    break 'identity;
                }
            }
        }
    }

    if matched.is_none() {
        if let Some(app_name) = app_name {
            for adapter in &registry.platforms {
                if adapter
                    .app_names
                    .iter()
                    .any(|candidate| eq_text(app_name, candidate))
                {
                    matched = Some((adapter, "app_name"));
                    break;
                }
            }
        }
    }

    if matched.is_none() {
        if let Some(title) = title {
            let no_app_identity = app_id.is_none() && app_name.is_none();
            let is_host = no_app_identity
                || app_id.is_some_and(|id| {
                    registry.platforms.iter().any(|adapter| {
                        adapter
                            .host_bundle_ids
                            .iter()
                            .any(|host| eq_text(id, host))
                    })
                })
                || app_name.is_some_and(|name| {
                    registry.platforms.iter().any(|adapter| {
                        adapter
                            .host_app_names
                            .iter()
                            .any(|host| eq_text(name, host))
                    })
                });
            if is_host {
                for adapter in &registry.platforms {
                    if adapter
                        .window_title_contains
                        .iter()
                        .any(|pattern| !pattern.trim().is_empty() && contains_text(title, pattern))
                    {
                        matched = Some((adapter, "window_title"));
                        break;
                    }
                }
            }
        }
    }

    let (adapter, matched_by) = match matched {
        Some((adapter, matched_by)) => (Some(adapter.clone()), Some(matched_by.to_string())),
        None => (None, None),
    };
    let platform = BuddyPlatformDto {
        known: adapter.is_some(),
        id: adapter.as_ref().map(|adapter| adapter.id.clone()),
        name: adapter.as_ref().map(|adapter| adapter.name.clone()),
        matched_by,
        app_name: context.name.clone(),
        app_id: context.bundle_id.clone(),
        window_title: context.window_title.clone(),
    };
    Ok((platform, adapter))
}

fn unknown_platform_result(ocr_text: &str, platform: &BuddyPlatformDto) -> BuddyResultDto {
    let app_label = platform
        .app_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .or_else(|| {
            platform
                .app_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
        })
        .unwrap_or("未知软件");
    let mut source_note = format!("当前软件：{app_label}");
    if let Some(title) = platform
        .window_title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        source_note.push_str(&format!(" · 窗口「{}」", truncate_label(title, 36)));
    }
    source_note.push_str(" · 尚未适配");
    BuddyResultDto {
        found: false,
        confidence: None,
        entry: None,
        platform: platform.clone(),
        ocr_text: ocr_text.to_string(),
        speech: format!("当前软件 {app_label} 还没有适配，我没有套用 WorkBuddy 的知识库。"),
        source_note,
        matched_keyword: None,
    }
}

fn normalize(input: &str) -> String {
    input
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(|character| character.to_lowercase())
        .collect()
}

fn match_result(
    ocr_text: &str,
    platform: &BuddyPlatformDto,
    adapter: Option<&PlatformAdapter>,
) -> Result<BuddyResultDto, String> {
    let Some(adapter) = adapter.filter(|_| platform.known) else {
        return Ok(unknown_platform_result(ocr_text, platform));
    };
    let platform_name = platform.name.as_deref().unwrap_or(&adapter.name).to_string();
    let knowledge = knowledge_for_adapter(adapter)?;
    let normalized_text = normalize(ocr_text);
    let text_len = normalized_text.chars().count().max(1) as f64;
    let mut best: Option<(&KnowledgeEntry, f64, String)> = None;

    if !normalized_text.is_empty() {
        for entry in &knowledge.entries {
            let normalized_title = normalize(&entry.title);
            if !normalized_title.is_empty() && normalized_text == normalized_title {
                let better = best
                    .as_ref()
                    .map(|(_, score, _)| 0.96 > score + f64::EPSILON)
                    .unwrap_or(true);
                if better {
                    best = Some((entry, 0.96, entry.title.clone()));
                }
            }
            for keyword in &entry.keywords {
                let normalized_keyword = normalize(keyword);
                if normalized_keyword.is_empty() {
                    continue;
                }
                let keyword_len = normalized_keyword.chars().count();
                let contains = normalized_text.contains(&normalized_keyword);
                let exact = normalized_text == normalized_keyword;
                if !contains {
                    continue;
                }
                let score = if exact {
                    0.96
                } else {
                    (0.78 + 0.16 * (keyword_len as f64 / text_len).min(1.0)).min(0.95)
                };
                let better = best
                    .as_ref()
                    .map(|(_, current, _)| score > current + f64::EPSILON)
                    .unwrap_or(true);
                if better {
                    best = Some((entry, score, keyword.clone()));
                }
            }
        }
    }

    let Some((entry, score, keyword)) = best.filter(|(_, score, _)| *score >= MATCH_THRESHOLD) else {
        return Ok(BuddyResultDto {
            found: false,
            confidence: None,
            entry: None,
            platform: platform.clone(),
            ocr_text: ocr_text.to_string(),
            speech: format!(
                "我没有认出这个区域。读到的文字是：{}。试试框住按钮上的文字再选一次。",
                ocr_text.trim()
            ),
            source_note: format!("{platform_name} 知识库未命中"),
            matched_keyword: None,
        });
    };

    let entry_dto = BuddyEntryDto {
        id: entry.id.clone(),
        title: entry.title.clone(),
        category: entry.category.clone(),
        summary: entry.summary.clone(),
        steps: entry.steps.clone(),
        example: entry.example.clone(),
        tip: entry.tip.clone(),
    };
    let confidence = (score * 100.0).round().clamp(0.0, 100.0) as u8;
    let speech = format!(
        "{}。怎么用：{} 举个例子：{} 小提示：{}",
        entry.summary,
        entry
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| format!("第{}步，{}。", index + 1, step))
            .collect::<Vec<_>>()
            .join(""),
        entry.example,
        entry.tip
    );

    Ok(BuddyResultDto {
        found: true,
        confidence: Some(confidence),
        entry: Some(entry_dto),
        platform: platform.clone(),
        ocr_text: ocr_text.to_string(),
        speech,
        source_note: format!(
            "来自 {platform_name} 知识库整理（WorkBuddy 5.13.2）· 命中「{keyword}」"
        ),
        matched_keyword: Some(keyword),
    })
}

fn stop_speech_internal(state: &BuddyState) {
    if let Ok(mut speech) = state.speech.lock() {
        if let Some(mut child) = speech.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn emit_armed(app: &AppHandle, armed: bool) {
    let _ = app.emit_to("buddy-ball", "buddy-armed", armed);
}

fn hide_card_for_capture(app: &AppHandle) {
    stop_speech_internal(&app.state::<BuddyState>());
    if let Some(card) = app.get_webview_window("buddy-card") {
        let _ = card.hide();
        // Flush the hide before the display freeze so the card never gets baked into the frozen backdrop.
        if card.is_visible().unwrap_or(false) {
            log::warn!("[buddy] card is still visible after hide request");
        }
    }
}

/// Arm or disarm the two-step capture. Arming hides any card and installs a
/// best-effort global Escape listener; disarming tears that listener down.
fn set_armed(app: &AppHandle, armed: bool) -> Result<bool, String> {
    let previous = {
        let state = app.state::<BuddyState>();
        let mut guard = state
            .armed
            .lock()
            .map_err(|_| "BuddyGuide 待命状态不可用".to_string())?;
        let previous = *guard;
        *guard = armed;
        previous
    };
    if previous == armed {
        if !armed {
            let stale = app
                .state::<BuddyState>()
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
        app.state::<BuddyState>()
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
                    log::warn!("[buddy] failed to cancel armed state: {error}");
                }
            }
        });
        match platform::start_key_monitor(callback) {
            Ok(monitor) => {
                let still_armed = app
                    .state::<BuddyState>()
                    .armed
                    .lock()
                    .map(|armed| *armed)
                    .unwrap_or(false);
                if still_armed {
                    if let Ok(mut guard) = app.state::<BuddyState>().escape_monitor.lock() {
                        *guard = Some(monitor);
                    }
                } else {
                    drop(monitor);
                }
            }
            Err(error) => {
                // Escape is a convenience; right-click still cancels when the
                // global monitor is unavailable.
                log::warn!("[buddy] armed Escape monitor unavailable: {error}");
            }
        }
    }

    emit_armed(app, armed);
    log::info!("[buddy] armed={armed}");
    Ok(armed)
}

fn freeze_and_start_capture(app: &AppHandle) -> Result<(), String> {
    let _ = set_armed(app, false);
    hide_card_for_capture(app);
    #[cfg(target_os = "linux")]
    {
        return Err("BuddyGuide 目前仅支持 macOS 和 Windows".to_string());
    }
    #[cfg(not(target_os = "linux"))]
    {
        let context = platform::frontmost_application_context();
        if let Some(context) = context.as_ref() {
            log::info!(
                "[buddy] target app pid={} name={:?} app_id={:?} window={:?}",
                context.pid,
                context.name,
                context.bundle_id,
                context.window_title
            );
        } else {
            log::warn!("[buddy] no frontmost application context at freeze");
        }
        let origin = context
            .as_ref()
            .map(|context| (context.pid, context.name.clone()))
            .or_else(|| {
                app.state::<BuddyState>()
                    .origin
                    .lock()
                    .ok()
                    .and_then(|origin| origin.clone())
            });
        {
            let state = app.state::<BuddyState>();
            let mut target = state
                .target
                .lock()
                .map_err(|_| "BuddyGuide 目标软件状态不可用".to_string())?;
            *target = context;
        }
        match crate::commands::start_capture_with_mode_from(app.clone(), CaptureMode::Buddy, origin)
        {
            Ok(_) => Ok(()),
            Err(error) => {
                if app.get_webview_window("buddy-card").is_some() {
                    platform::show_window_without_activation(
                        app,
                        "buddy-card",
                        TransientWindowRole::CompletionFeedback,
                    );
                }
                Err(error)
            }
        }
    }
}

fn place_ball(app: &AppHandle) -> Result<(), String> {
    let Some(ball) = app.get_webview_window("buddy-ball") else {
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
        .state::<BuddyState>()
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

fn create_ball_window(app: &AppHandle) -> Result<(), String> {
    let policy = TransientWindowRole::CompletionFeedback;
    let window = WebviewWindowBuilder::new(
        app,
        "buddy-ball",
        WebviewUrl::App("index.html?window=buddy-ball".into()),
    )
    .title("指路球 BuddyGuide")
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
    .map_err(|error| format!("Could not create BuddyGuide ball: {error}"))?;
    window.on_menu_event(|window, event| match event.id().as_ref() {
        BALL_MENU_CANCEL_ARMED => {
            if let Err(error) = set_armed(window.app_handle(), false) {
                log::error!("[buddy] cancel armed failed: {error}");
            }
        }
        BALL_MENU_OPEN_LIBRARY => {
            let _ = set_armed(window.app_handle(), false);
            if let Err(error) =
                crate::show_library_window(window.app_handle(), "buddy-ball-menu")
            {
                log::error!("[buddy] control panel open failed: {error}");
            }
        }
        BALL_MENU_HIDE_BALL => {
            let _ = set_armed(window.app_handle(), false);
            if let Err(error) = window.hide() {
                log::error!("[buddy] hide ball failed: {error}");
            }
        }
        _ => {}
    });
    platform::configure_transient_window(&window, policy);
    platform::set_window_capture_excluded(app, "buddy-ball", true);
    place_ball(app)?;
    platform::show_window_without_activation(app, "buddy-ball", policy);
    Ok(())
}

pub fn ensure_ball_window(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window("buddy-ball").is_some() {
        return Ok(());
    }
    create_ball_window(app)
}

#[tauri::command]
pub fn buddy_show_ball(app: AppHandle) -> Result<(), String> {
    if app.get_webview_window("buddy-ball").is_none() {
        create_ball_window(&app)?;
        return Ok(());
    }
    place_ball(&app)?;
    platform::show_window_without_activation(&app, "buddy-ball", TransientWindowRole::CompletionFeedback);
    Ok(())
}

#[tauri::command]
pub fn buddy_hide_ball(app: AppHandle) -> Result<(), String> {
    let _ = set_armed(&app, false);
    if let Some(ball) = app.get_webview_window("buddy-ball") {
        ball.hide().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn buddy_show_ball_menu(app: AppHandle) -> Result<(), String> {
    let Some(ball) = app.get_webview_window("buddy-ball") else {
        return Ok(());
    };
    let armed = app
        .state::<BuddyState>()
        .armed
        .lock()
        .map(|armed| *armed)
        .unwrap_or(false);
    let open_library = MenuItem::with_id(
        &app,
        BALL_MENU_OPEN_LIBRARY,
        "打开控制面板",
        true,
        None::<&str>,
    )
    .map_err(|error| error.to_string())?;
    let hide_ball =
        MenuItem::with_id(&app, BALL_MENU_HIDE_BALL, "隐藏悬浮球", true, None::<&str>)
            .map_err(|error| error.to_string())?;
    let cancel_armed = if armed {
        Some(
            MenuItem::with_id(&app, BALL_MENU_CANCEL_ARMED, "取消待命", true, None::<&str>)
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let menu = if let Some(cancel) = cancel_armed.as_ref() {
        Menu::with_items(&app, &[cancel, &open_library, &hide_ball])
    } else {
        Menu::with_items(&app, &[&open_library, &hide_ball])
    }
    .map_err(|error| error.to_string())?;
    // Open above the ball instead of at the pointer, otherwise the menu covers
    // the top half of the 80pt ball. Position is relative to the ball window's
    // top-left corner; right edges align with an 8pt gap.
    let menu_position = if cancel_armed.is_some() {
        LogicalPosition::new(-32.0, -88.0)
    } else {
        LogicalPosition::new(-32.0, -66.0)
    };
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
pub fn buddy_ball_tap(app: AppHandle) -> Result<bool, String> {
    let armed = {
        let state = app.state::<BuddyState>();
        let value = *state
            .armed
            .lock()
            .map_err(|_| "BuddyGuide 待命状态不可用".to_string())?;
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
pub fn buddy_is_armed(app: AppHandle) -> bool {
    app.state::<BuddyState>()
        .armed
        .lock()
        .map(|armed| *armed)
        .unwrap_or(false)
}

/// Re-select from a visible card without another arming click: freeze the
/// current screen and re-read the target application immediately.
#[tauri::command]
pub fn buddy_start_capture(app: AppHandle) -> Result<(), String> {
    freeze_and_start_capture(&app)
}

fn default_card_origin(app: &AppHandle) -> Result<(f64, f64), String> {
    let (origin_x, origin_y, display_w, display_h, _) = primary_display_bounds(app)?;
    let (ball_x, ball_y) = app
        .get_webview_window("buddy-ball")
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

fn position_card(card: &WebviewWindow, app: &AppHandle) -> Result<(), String> {
    let height = card_height(app);
    let (origin_x, origin_y, display_w, display_h, scale) = primary_display_bounds(app)?;
    let min_x = origin_x + 8.0;
    let min_y = origin_y + 8.0;
    let max_x = (origin_x + display_w - CARD_WIDTH - 8.0).max(min_x);
    let max_y = (origin_y + display_h - height - 8.0).max(min_y);
    let manual = app
        .state::<BuddyState>()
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
    log::info!("[buddy] card position x={x:.1} y={y:.1} height={height:.0}");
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

fn reset_card_height(app: &AppHandle) {
    if let Ok(mut height) = app.state::<BuddyState>().card_height.lock() {
        *height = None;
    }
}

fn create_or_update_card(
    app: &AppHandle,
    result: &BuddyResultDto,
) -> Result<(), String> {
    let policy = TransientWindowRole::CompletionFeedback;
    reset_card_height(app);
    if let Some(card) = app.get_webview_window("buddy-card") {
        clear_card_hit_rects(app);
        let _ = card.set_size(LogicalSize::new(CARD_WIDTH, CARD_HEIGHT));
        position_card(&card, app)?;
        let _ = card.emit("buddy-result", result);
        platform::show_window_without_activation(app, "buddy-card", policy);
        return Ok(());
    }

    let card = WebviewWindowBuilder::new(
        app,
        "buddy-card",
        WebviewUrl::App("index.html?window=buddy-card".into()),
    )
    .title("指路球 BuddyGuide")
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
    .map_err(|error| format!("Could not create BuddyGuide card: {error}"))?;
    platform::configure_transient_window(&card, policy);
    platform::set_window_capture_excluded(app, "buddy-card", true);
    set_card_click_through(&card, true);
    position_card(&card, app)?;
    platform::show_window_without_activation(app, "buddy-card", policy);
    Ok(())
}

#[tauri::command]
pub fn buddy_show_result(
    window: WebviewWindow,
    app: AppHandle,
    text: String,
    _selection: RectDto,
) -> Result<(), String> {
    if window.label() != "overlay" {
        return Err("BuddyGuide 只能从选区窗口调用".to_string());
    }
    let target = {
        let state = app.state::<BuddyState>();
        let value = state
            .target
            .lock()
            .map_err(|_| "BuddyGuide 目标软件状态不可用".to_string())?
            .clone();
        value
    };
    let (platform, adapter) = resolve_platform(target.as_ref())?;
    log::info!(
        "[buddy] result platform known={} id={:?} app={:?} app_id={:?} title={:?} matched_by={:?}",
        platform.known,
        platform.id,
        platform.app_name,
        platform.app_id,
        platform.window_title,
        platform.matched_by
    );
    let result = match_result(&text, &platform, adapter.as_ref())?;
    {
        let state = app.state::<BuddyState>();
        *state
            .result
            .lock()
            .map_err(|_| "BuddyGuide 状态不可用".to_string())? = Some(result.clone());
    }
    create_or_update_card(&app, &result)
}

#[tauri::command]
pub fn buddy_current_result(state: State<BuddyState>) -> Option<BuddyResultDto> {
    state.result.lock().ok().and_then(|result| result.clone())
}

/// Snapshot the app that is frontmost before the floating ball takes a click.
/// Restoring this app after capture keeps Kiri's library from popping forward.
#[tauri::command]
pub fn buddy_remember_origin(app: AppHandle) -> Result<(), String> {
    let Some(origin) = platform::frontmost_application() else {
        return Ok(());
    };
    log::info!("[buddy] remembered origin pid={} name={:?}", origin.0, origin.1);
    let state = app.state::<BuddyState>();
    let mut guard = state
        .origin
        .lock()
        .map_err(|_| "BuddyGuide 来源应用状态不可用".to_string())?;
    *guard = Some(origin);
    Ok(())
}

/// Cards stay click-through by default; the frontend reports the rectangles
/// of its own interactive controls so only those small hit areas accept clicks.
#[tauri::command]
pub fn buddy_set_card_hit_rects(
    window: WebviewWindow,
    state: State<BuddyState>,
    rects: Vec<RectDto>,
) -> Result<(), String> {
    if window.label() != "buddy-card" {
        return Ok(());
    }
    let mut guard = state
        .hit_rects
        .lock()
        .map_err(|_| "BuddyGuide 按钮区域状态不可用".to_string())?;
    *guard = rects;
    Ok(())
}

#[tauri::command]
pub fn buddy_sync_card_hit_test(
    app: AppHandle,
    window: WebviewWindow,
    state: State<BuddyState>,
) -> Result<bool, String> {
    if window.label() != "buddy-card" {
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
            .map_err(|_| "BuddyGuide 按钮区域状态不可用".to_string())?;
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
pub fn buddy_remember_ball_position(
    app: AppHandle,
    window: WebviewWindow,
    x: f64,
    y: f64,
) -> Result<(), String> {
    if window.label() != "buddy-ball" {
        return Ok(());
    }
    if !x.is_finite() || !y.is_finite() {
        return Err("BuddyGuide 悬浮球位置无效".to_string());
    }
    let (origin_x, origin_y, display_w, display_h, _) = primary_display_bounds(&app)?;
    let min_x = origin_x + 8.0;
    let min_y = origin_y + 8.0;
    let max_x = (origin_x + display_w - BALL_SIZE - 8.0).max(min_x);
    let max_y = (origin_y + display_h - BALL_SIZE - 8.0).max(min_y);
    let x = x.clamp(min_x, max_x);
    let y = y.clamp(min_y, max_y);
    {
        let state = app.state::<BuddyState>();
        let mut guard = state
            .ball_position
            .lock()
            .map_err(|_| "BuddyGuide 悬浮球位置状态不可用".to_string())?;
        *guard = Some((x, y));
    }
    window
        .set_position(LogicalPosition::new(x, y))
        .map_err(|error| error.to_string())?;
    log::info!("[buddy] remembered ball position x={x:.1} y={y:.1}");
    if let Some(card) = app.get_webview_window("buddy-card") {
        let card_has_manual_position = app
            .state::<BuddyState>()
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
pub fn buddy_remember_card_position(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "buddy-card" {
        return Ok(());
    }
    let scale = window.scale_factor().map_err(|error| error.to_string())?;
    let position = window
        .outer_position()
        .map_err(|error| error.to_string())?;
    let x = position.x as f64 / scale;
    let y = position.y as f64 / scale;
    {
        let state = app.state::<BuddyState>();
        let mut guard = state
            .manual_position
            .lock()
            .map_err(|_| "BuddyGuide 位置状态不可用".to_string())?;
        *guard = Some((x, y));
    }
    log::info!("[buddy] remembered card position x={x:.1} y={y:.1}");
    Ok(())
}

/// The renderer reports its measured height after resizing; before the user
/// drags the card, keep the bottom edge anchored just above the floating ball.
#[tauri::command]
pub fn buddy_sync_card_height(
    app: AppHandle,
    window: WebviewWindow,
    height: f64,
) -> Result<(), String> {
    if window.label() != "buddy-card" || !height.is_finite() {
        return Ok(());
    }
    let height = height.clamp(220.0, 760.0);
    let has_manual_position = {
        let state = app.state::<BuddyState>();
        *state
            .card_height
            .lock()
            .map_err(|_| "BuddyGuide 卡片高度状态不可用".to_string())? = Some(height);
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
pub fn buddy_speak(app: AppHandle, text: String) -> Result<(), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let state = app.state::<BuddyState>();
    stop_speech_internal(&state);

    #[cfg(target_os = "macos")]
    {
        let child = std::process::Command::new("say")
            .arg("-r")
            .arg("190")
            .arg(trimmed)
            .spawn()
            .map_err(|error| format!("语音播报启动失败：{error}"))?;
        *state
            .speech
            .lock()
            .map_err(|_| "BuddyGuide 语音状态不可用".to_string())? = Some(child);
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (&app, &state);
        Err("语音播报目前仅支持 macOS，请试浏览器语音".to_string())
    }
}

#[tauri::command]
pub fn buddy_stop_speaking(app: AppHandle) {
    stop_speech_internal(&app.state::<BuddyState>());
}

#[tauri::command]
pub fn buddy_close_card(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "buddy-card" {
        return Ok(());
    }
    stop_speech_internal(&app.state::<BuddyState>());
    window.close().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workbuddy_context(
        name: Option<&str>,
        bundle_id: Option<&str>,
        window_title: Option<&str>,
    ) -> ApplicationContext {
        ApplicationContext {
            pid: 4242,
            name: name.map(str::to_string),
            bundle_id: bundle_id.map(str::to_string),
            window_title: window_title.map(str::to_string),
        }
    }

    fn match_workbuddy(text: &str) -> BuddyResultDto {
        let context = workbuddy_context(
            Some("WorkBuddy"),
            Some("com.tencent.workbuddy.mac"),
            Some("WorkBuddy"),
        );
        let (platform, adapter) = resolve_platform(Some(&context)).expect("platform");
        match_result(text, &platform, adapter.as_ref()).expect("result")
    }

    #[test]
    fn knowledge_base_is_valid() {
        let knowledge = load_knowledge().expect("valid knowledge base");
        assert!(knowledge.entries.len() >= 10);
        for entry in &knowledge.entries {
            assert!(!entry.title.is_empty());
            assert!(!entry.summary.is_empty());
            assert!(!entry.steps.is_empty());
            assert!(!entry.keywords.is_empty());
        }
    }

    #[test]
    fn platform_registry_is_valid() {
        let registry = load_platforms().expect("valid platform registry");
        assert!(!registry.platforms.is_empty());
        for adapter in &registry.platforms {
            assert!(!adapter.id.is_empty());
            assert!(!adapter.name.is_empty());
            assert!(!adapter.bundle_ids.is_empty() || !adapter.exe_names.is_empty());
            knowledge_for_adapter(adapter).expect("bundled knowledge base");
        }
    }

    #[test]
    fn matches_native_workbuddy_by_bundle_id() {
        let context = workbuddy_context(
            Some("WorkBuddy"),
            Some("com.tencent.workbuddy.mac"),
            Some("随便一个窗口标题"),
        );
        let (platform, adapter) = resolve_platform(Some(&context)).expect("platform");
        assert!(platform.known);
        assert_eq!(platform.id.as_deref(), Some("workbuddy"));
        assert_eq!(platform.matched_by.as_deref(), Some("app_id"));
        let result = match_result("定时任务", &platform, adapter.as_ref()).expect("result");
        assert!(result.found);
        assert_eq!(result.entry.expect("entry").title, "定时任务");
    }

    #[test]
    fn matches_browser_hosted_workbuddy_by_window_title() {
        let context = workbuddy_context(
            Some("Google Chrome"),
            Some("com.google.Chrome"),
            Some("WorkBuddy - 你的工作搭子"),
        );
        let (platform, adapter) = resolve_platform(Some(&context)).expect("platform");
        assert!(platform.known);
        assert_eq!(platform.id.as_deref(), Some("workbuddy"));
        assert_eq!(platform.matched_by.as_deref(), Some("window_title"));
        let result = match_result("定时任务", &platform, adapter.as_ref()).expect("result");
        assert!(result.found);
    }

    #[test]
    fn unrelated_browser_page_does_not_match_platform() {
        let context = workbuddy_context(
            Some("Google Chrome"),
            Some("com.google.Chrome"),
            Some("谷歌搜索 - 国内版 Bing"),
        );
        let (platform, adapter) = resolve_platform(Some(&context)).expect("platform");
        assert!(!platform.known);
        assert!(adapter.is_none());
        let result = match_result("定时任务", &platform, adapter.as_ref()).expect("result");
        assert!(!result.found);
        assert!(result.entry.is_none());
        assert!(!result.platform.known);
        assert!(result.speech.contains("还没有适配"));
        assert!(result.source_note.contains("尚未适配"));
    }

    #[test]
    fn unknown_software_never_gets_workbuddy_knowledge() {
        let context = workbuddy_context(
            Some("备忘录"),
            Some("com.apple.Notes"),
            Some("WorkBuddy 笔记"),
        );
        let (platform, adapter) = resolve_platform(Some(&context)).expect("platform");
        assert!(!platform.known, "a non-host app title must not match WorkBuddy");
        let result = match_result("定时任务", &platform, adapter.as_ref()).expect("result");
        assert!(!result.found);
        assert!(result.entry.is_none());
        assert!(result.confidence.is_none());
        assert_eq!(result.platform.app_name.as_deref(), Some("备忘录"));
        assert!(result.source_note.contains("尚未适配"));
    }

    #[test]
    fn matches_exact_title() {
        let result = match_workbuddy("定时任务");
        assert!(result.found);
        assert_eq!(result.entry.expect("entry").title, "定时任务");
        assert_eq!(result.confidence, Some(96));
        assert!(result.platform.known);
    }

    #[test]
    fn matches_keyword_with_extra_ocr_text() {
        let result = match_workbuddy("助理 BETA");
        assert!(result.found);
        assert_eq!(result.entry.expect("entry").title, "助理");
    }

    #[test]
    fn returns_unknown_for_unrelated_text_in_known_platform() {
        let result = match_workbuddy("今天天气不错");
        assert!(!result.found);
        assert!(result.entry.is_none());
        assert!(result.platform.known);
        assert!(result.speech.contains("没有认出"));
    }

    #[test]
    fn matches_real_workbuddy_home_labels() {
        let cases = [
            ("今天帮你做些什么？@ 添加上下文，/调用技能与指令", "任务输入框"),
            ("DeepSeek-V4.1-Flash", "模型选择"),
            ("允许完全访问", "权限与分组"),
            ("最近", "最近任务"),
            ("查看更多 (2)", "置顶任务"),
            ("制作PPT", "快捷能力标签"),
            ("金融服务", "快捷能力标签"),
            ("零基础考公每日学习计划", "示例问题"),
        ];
        for (ocr_text, expected_title) in cases {
            let result = match_workbuddy(ocr_text);
            assert!(result.found, "expected match for {ocr_text}");
            assert_eq!(result.entry.expect("entry").title, expected_title);
        }
    }
}
