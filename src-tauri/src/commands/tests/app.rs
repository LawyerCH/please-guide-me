use crate::commands::ShortcutRegistrationStatus;
use crate::commands::app::{sanitize_frontend_log, shortcut_settings_read_allowed, shortcut_status};

#[test]
fn shortcut_settings_read_access_only_allows_library_and_fixed_control_panel() {
    for label in ["library", "control-panel"] {
        assert!(shortcut_settings_read_allowed(label));
    }
    for label in ["", "overlay", "countdown", "editor", "control-panel-stale", "library-other"] {
        assert!(!shortcut_settings_read_allowed(label), "{label}");
    }
}

#[test]
fn frontend_error_log_is_single_line_and_bounded() {
    let sanitized = sanitize_frontend_log(format!("first\nsecond\0{}", "界".repeat(2_000)));
    assert!(!sanitized.chars().any(char::is_control));
    assert!(sanitized.len() <= 4 * 1024);
    assert!(sanitized.starts_with("first second "));
}

#[test]
fn shortcut_status_reflects_native_registration() {
    let enabled = shortcut_status(Some(crate::shortcut_settings::default_binding()), true);
    assert_eq!(
        enabled.label,
        crate::core::shortcut::KIRI_CAPTURE.display_label()
    );
    assert_eq!(enabled.status, ShortcutRegistrationStatus::Enabled);
    assert_eq!(serde_json::to_value(&enabled).unwrap()["status"], "enabled");

    let occupied = shortcut_status(Some(crate::shortcut_settings::default_binding()), false);
    assert_eq!(
        occupied.label,
        crate::core::shortcut::KIRI_CAPTURE.display_label()
    );
    assert_eq!(occupied.status, ShortcutRegistrationStatus::Occupied);
    assert_eq!(
        serde_json::to_value(&occupied).unwrap()["status"],
        "occupied"
    );
    let disabled = shortcut_status(None, false);
    assert!(disabled.label.is_empty());
    assert_eq!(disabled.status, ShortcutRegistrationStatus::Disabled);
    assert_eq!(serde_json::to_value(&disabled).unwrap()["status"], "disabled");
}
