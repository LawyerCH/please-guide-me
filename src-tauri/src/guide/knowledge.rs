//! Guide knowledge base and platform adapter registry.
//! Everything app-specific (bundle ids, titles, capture hints, knowledge) is data under
//! `src-tauri/resources/guide/`; this module only loads and matches it.

use serde::{Deserialize, Serialize};

use crate::platform::ApplicationContext;

const KNOWLEDGE: &str = include_str!("../../resources/guide/knowledge/workbuddy.json");
const PLATFORM_REGISTRY: &str = include_str!("../../resources/guide/platforms.json");
const MATCH_THRESHOLD: f64 = 0.80;

#[derive(Deserialize)]
struct KnowledgeBase {
    app: String,
    version: String,
    entries: Vec<KnowledgeEntry>,
}

#[derive(Deserialize)]
struct PlatformRegistry {
    platforms: Vec<PlatformAdapter>,
}

#[derive(Deserialize, Clone)]
pub(super) struct PlatformAdapter {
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
    #[serde(default)]
    capture_hint: Option<String>,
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
pub struct GuideEntryDto {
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
pub struct GuidePlatformDto {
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
pub struct GuideResultDto {
    pub found: bool,
    pub confidence: Option<u8>,
    pub entry: Option<GuideEntryDto>,
    pub platform: GuidePlatformDto,
    pub ocr_text: String,
    pub speech: String,
    pub source_note: String,
    pub matched_keyword: Option<String>,
}

#[cfg(test)]
fn load_knowledge() -> Result<KnowledgeBase, String> {
    serde_json::from_str(KNOWLEDGE).map_err(|error| format!("Guide 知识库格式错误：{error}"))
}

fn load_platforms() -> Result<PlatformRegistry, String> {
    serde_json::from_str(PLATFORM_REGISTRY)
        .map_err(|error| format!("Guide 平台适配器格式错误：{error}"))
}

fn knowledge_for_adapter(adapter: &PlatformAdapter) -> Result<KnowledgeBase, String> {
    let source = match adapter.knowledge.as_str() {
        "workbuddy.json" => KNOWLEDGE,
        other => {
            return Err(format!(
                "Guide 平台 {} 的知识库 {} 未内置",
                adapter.id, other
            ))
        }
    };
    serde_json::from_str(source)
        .map_err(|error| format!("Guide 知识库格式错误：{error}"))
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
pub(super) fn resolve_platform(
    context: Option<&ApplicationContext>,
) -> Result<(GuidePlatformDto, Option<PlatformAdapter>), String> {
    let registry = load_platforms()?;
    let Some(context) = context else {
        return Ok((
            GuidePlatformDto {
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
    let platform = GuidePlatformDto {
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

/// Platform-owned copy shown in the selection overlay for a guide capture.
pub(crate) fn capture_hint_for_context(context: Option<&ApplicationContext>) -> Option<String> {
    let (platform, adapter) = resolve_platform(context).ok()?;
    if !platform.known {
        return None;
    }
    adapter
        .and_then(|adapter| adapter.capture_hint)
        .map(|hint| hint.trim().to_string())
        .filter(|hint| !hint.is_empty())
}

fn unknown_platform_result(ocr_text: &str, platform: &GuidePlatformDto) -> GuideResultDto {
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
    GuideResultDto {
        found: false,
        confidence: None,
        entry: None,
        platform: platform.clone(),
        ocr_text: ocr_text.to_string(),
        speech: format!("当前软件 {app_label} 还没有适配，我没有套用其它软件的知识。"),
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

pub(super) fn match_result(
    ocr_text: &str,
    platform: &GuidePlatformDto,
    adapter: Option<&PlatformAdapter>,
) -> Result<GuideResultDto, String> {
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
        return Ok(GuideResultDto {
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

    let entry_dto = GuideEntryDto {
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

    Ok(GuideResultDto {
        found: true,
        confidence: Some(confidence),
        entry: Some(entry_dto),
        platform: platform.clone(),
        ocr_text: ocr_text.to_string(),
        speech,
        source_note: format!(
            "来自 {} 知识库 v{} · 命中「{keyword}」",
            knowledge.app, knowledge.version
        ),
        matched_keyword: Some(keyword),
    })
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

    fn match_workbuddy(text: &str) -> GuideResultDto {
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
