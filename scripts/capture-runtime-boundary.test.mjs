import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { readCommandsSource } from "./helpers/rust-commands-source.mjs";
import { extractRustFunction } from "./helpers/rust-source.mjs";

const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const rustRoot = join(repositoryRoot, "src-tauri", "src");
const removedFixtureSwitch = ["KIRI", "CAPTURE", "FIXTURE"].join("_");

function requiredFunction(source, name) {
  const body = extractRustFunction(source, name);
  assert.ok(body, `${name} must remain present`);
  return body;
}

function rustSources(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return rustSources(path);
    return entry.isFile() && entry.name.endsWith(".rs") ? [path] : [];
  });
}

test("the interactive runtime cannot replace the desktop with a capture fixture", () => {
  const offenders = rustSources(rustRoot)
    .filter((path) => readFileSync(path, "utf8").includes(removedFixtureSwitch))
    .map((path) => path.slice(repositoryRoot.length + 1));

  assert.deepEqual(offenders, []);
});

test("the click ripple stays passive so recording hotkeys keep focus", () => {
  const rippleBuilder = requiredFunction(
    readCommandsSource(rustRoot),
    "create_ripple_window",
  );
  assert.match(rippleBuilder, /\.focused\(false\)/);
  assert.match(rippleBuilder, /set_window_click_through\(app, "ripple"\)/);
});

test("the keystroke overlay stays passive and is removed with its recording", () => {
  const commands = readCommandsSource(rustRoot);
  const keysBuilder = requiredFunction(commands, "create_keys_window");
  assert.match(keysBuilder, /\.focused\(false\)/);
  assert.match(keysBuilder, /\.focusable\(false\)/);
  assert.match(keysBuilder, /set_window_click_through\(app, "keys"\)/);
  // Unlike the recording controls, the overlay is meant to be captured.
  assert.doesNotMatch(keysBuilder, /set_content_protected|set_window_capture_excluded/);

  // The monitor and its window only live for the recording that asked for them.
  assert.match(
    requiredFunction(commands, "cleanup_abandoned_recording"),
    /stop_click_monitor\(app\);\s*stop_key_monitor\(app\);/,
    "a cancelled recording must remove the key monitor",
  );
  assert.match(
    commands,
    /stop_click_monitor\(&app\);\s*stop_key_monitor\(&app\);\s*close_recording_windows\(&app\);/,
    "a finished recording must remove the key monitor before closing its windows",
  );
  assert.match(commands, /\["countdown", "control-panel", "recording-region", "ripple", "keys"\]/);
  const capabilities = JSON.parse(
    readFileSync(join(repositoryRoot, "src-tauri", "capabilities", "default.json"), "utf8"),
  );
  assert.ok(capabilities.windows.includes("keys"), "the overlay window needs its event capability");
});

test("keystroke labels are never logged or persisted", () => {
  const app = readFileSync(join(rustRoot, "lib.rs"), "utf8");
  const monitor = requiredFunction(app, "ensure_key_monitor");
  const formatter = readFileSync(join(rustRoot, "core", "key_combo.rs"), "utf8");
  assert.match(monitor, /emit_to\("keys", "keys-press"/);
  assert.doesNotMatch(monitor, /\.emit\("keys-press"/);
  // Kiri's own pause/stop shortcuts must stay out of the exported video.
  assert.match(monitor, /is_recording_control_shortcut\(&handle, &stroke\)/);
  for (const source of [monitor, formatter]) {
    assert.doesNotMatch(source, /log::|println!|eprintln!|dbg!|append_error_log|save_preference/);
  }
});

for (const name of ["start_capture_with_mode", "linux_capture_commit"]) {
  test(`${name} rechecks scrolling capture while holding the shared transition lock`, () => {
    const body = requiredFunction(readCommandsSource(rustRoot), name);
    const transition = body.indexOf("let _transition = state.library_transition.lock().unwrap();");
    assert.ok(transition >= 0, "capture publication must hold the shared transition lock");
    const locked = body.slice(transition);
    const guard = locked.indexOf("crate::scroll_capture::ensure_idle(");
    const capture = locked.indexOf("state.capture.lock()");
    assert.ok(guard >= 0 && guard < capture, "the early preflight check cannot substitute for a recheck before capture state is read");
    if (name === "linux_capture_commit") {
      assert.match(
        locked.slice(guard, capture),
        /restore_capture_origin\(app, &prep\.hidden_windows, prep\.was_kiri_frontmost, prep\.pid\);[\s\S]*return Err\(error\);/,
        "a rejected post-portal commit must restore its preflight window state",
      );
    }
  });
}

test("scrolling capture transfers ownership under the same transition lock", () => {
  const source = readFileSync(join(rustRoot, "scroll_capture.rs"), "utf8");
  const start = requiredFunction(source, "start");
  assert.match(start, /^fn start\(app: AppHandle,/);
  const transition = start.indexOf("let _transition = state.library_transition.lock().unwrap();");
  const active = start.indexOf("let mut active = state.scroll_capture.0.lock().unwrap();");
  const take = start.indexOf("flow.session.take()");
  const publish = start.indexOf("*active = Some(");
  assert.ok(transition >= 0 && transition < active && active < take && take < publish);
  assert.doesNotMatch(start.slice(transition, publish), /drop\(_transition\)/);
});

test("capture confirmation finalizes only after its owner IPC returns", () => {
  const commands = readCommandsSource(rustRoot).replace(/\r\n?/g, "\n");
  const overlay = readFileSync(
    join(repositoryRoot, "src", "windows", "OverlayWindow.tsx"),
    "utf8",
  );

  const confirmation = requiredFunction(commands, "confirm_capture_inner");
  assert.doesNotMatch(
    confirmation,
    /defer_capture_overlay_close|window\.close\(\)|show_completion_preview/,
    "the synchronous backend callback must not destroy its owner or create feedback WebViews",
  );
  assert.match(
    commands,
    /pending_capture_completion[\s\S]*PendingCaptureCompletion/,
    "successful capture feedback must wait for overlay destruction",
  );
  const finalize = requiredFunction(
    commands,
    "finalize_confirmed_capture_after_overlay_destroyed",
  );
  assert.match(
    finalize,
    /present_saved_capture/,
    "completion feedback must run from the overlay destruction path",
  );
  assert.match(
    requiredFunction(commands, "present_saved_capture"),
    /show_completion_preview/,
    "presentation of the saved capture must create the completion preview",
  );
  const confirmationAwait = overlay.indexOf("await api.confirmCapture");
  const ownerCloseAwait = overlay.indexOf(
    "await getCurrentWindow().close()",
    confirmationAwait,
  );
  assert.ok(confirmationAwait >= 0, "the overlay must await capture confirmation");
  assert.ok(
    ownerCloseAwait > confirmationAwait,
    "the overlay must wait for the confirmation response before closing itself",
  );
  assert.doesNotMatch(
    overlay.slice(confirmationAwait, ownerCloseAwait),
    /\bcatch\b|\bfinally\b/,
    "the successful confirmation path must close before leaving its try block",
  );
});

test("Windows resident WebViews are dispatched outside IPC and event callbacks", () => {
  const commands = readCommandsSource(rustRoot);
  const state = readFileSync(join(rustRoot, "state.rs"), "utf8");
  const app = readFileSync(join(rustRoot, "lib.rs"), "utf8");
  const confirmation = requiredFunction(commands, "show_confirm_dialog");
  assert.match(confirmation, /#\[cfg\(windows\)\][\s\S]*window_tasks::dispatch/);
  assert.match(confirmation, /receiver\s*\.await/);
  assert.doesNotMatch(confirmation, /WebviewWindowBuilder/);
  for (const [source, name] of [[app, "show_library_window"], [state, "show_completion_toast"], [state, "show_completion_preview"]]) {
    const wrapper = requiredFunction(source, name);
    assert.match(wrapper, /#\[cfg\(windows\)\][\s\S]*window_tasks::dispatch/, name);
    assert.doesNotMatch(wrapper, /WebviewWindowBuilder/, name);
  }
  for (const name of ["empty_trash", "permanently_delete", "batch_permanently_delete"]) {
    const wrapper = requiredFunction(commands, name);
    assert.match(wrapper, /spawn_blocking/, `${name} must not wait for thumbnail or disk work on the UI thread`);
  }
});

test("the Rust function extractor follows nested blocks, literals, and comments", () => {
  const source = `\
fn before() {
    let ignored = "fn target(";
}
/// docs
pub(crate) fn target<'a>(value: &'a str) -> &'a str {
    let marker: &'static str = "x";
    if value == "}" {
        return "}";
    }
    let brace = '{';
    let unicode = '\\u{7D}';
    let raw = r#"}"#;
    /* } /* nested } */ still a comment } */
    match value {
        "x" => { value }
        _ => value,
    }
}
fn after() {
    target("");
}
`;
  const body = extractRustFunction(source, "target");
  assert.ok(body, "target must be extracted");
  assert.match(body, /^fn target<'a>\(value: &'a str\)/);
  assert.match(body, /match value/);
  assert.match(body, /_ => value,/);
  assert.doesNotMatch(body, /fn before|fn after/);
  assert.equal(extractRustFunction(source, "missing"), null);
  assert.equal(extractRustFunction(source, "before"), source.slice(0, source.indexOf("/// docs")).trimEnd());
  assert.equal(extractRustFunction(source, "after"), source.slice(source.indexOf("fn after()")).trimEnd());
});
