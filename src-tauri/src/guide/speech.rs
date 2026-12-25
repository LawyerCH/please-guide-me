//! Spoken explanation playback for the guide card.

use super::*;

/// Stop any speech process that is still running.
pub(super) fn stop_speech_internal(state: &GuideState) {
    if let Ok(mut speech) = state.speech.lock() {
        if let Some(mut child) = speech.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Speak one explanation. The macOS system voice is used locally; other platforms report that
/// native speech is unavailable so the card can fall back to Web Speech.
pub(super) fn speak(app: &AppHandle, text: String) -> Result<(), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let state = app.state::<GuideState>();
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
            .map_err(|_| "指路球语音状态不可用".to_string())? = Some(child);
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (&app, &state);
        Err("语音播报目前仅支持 macOS，请试浏览器语音".to_string())
    }
}
