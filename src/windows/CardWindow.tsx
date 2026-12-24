import React from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize } from "@tauri-apps/api/dpi";

interface BuddyEntryDto {
  id: string;
  title: string;
  category: string;
  summary: string;
  steps: string[];
  example: string;
  tip: string;
}

interface BuddyPlatformDto {
  known: boolean;
  id: string | null;
  name: string | null;
  matchedBy: string | null;
  appName: string | null;
  appId: string | null;
  windowTitle: string | null;
}

interface BuddyResultDto {
  found: boolean;
  confidence: number | null;
  entry: BuddyEntryDto | null;
  platform: BuddyPlatformDto | null;
  ocrText: string;
  speech: string;
  sourceNote: string;
  matchedKeyword: string | null;
}

const WINDOW_WIDTH = 388;

function useWindowHeight(ref: React.RefObject<HTMLDivElement | null>, ready: boolean) {
  React.useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    let lastHeight = 0;
    const apply = () => {
      const height = Math.ceil(element.getBoundingClientRect().height);
      if (height <= 0 || Math.abs(height - lastHeight) < 1) return;
      lastHeight = height;
      const clamped = Math.min(Math.max(height, 220), 760);
      void getCurrentWindow()
        .setSize(new LogicalSize(WINDOW_WIDTH, clamped))
        .then(() => {
          if (ready) return invoke("buddy_sync_card_height", { height: clamped });
        })
        .catch(() => {});
    };
    apply();
    const observer = new ResizeObserver(apply);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, ready]);
}

function speakWithFallback(text: string): Promise<void> {
  if (!text.trim()) return Promise.resolve();
  return invoke<void>("buddy_speak", { text }).catch((error) => {
    const synth = window.speechSynthesis;
    if (!synth || typeof SpeechSynthesisUtterance === "undefined") {
      throw error;
    }
    synth.cancel();
    const utterance = new SpeechSynthesisUtterance(text);
    utterance.lang = "zh-CN";
    utterance.rate = 1.05;
    synth.speak(utterance);
  });
}

export function CardWindow() {
  const [result, setResult] = React.useState<BuddyResultDto | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const spokenTextRef = React.useRef<string>("");
  const rootRef = React.useRef<HTMLDivElement | null>(null);
  useWindowHeight(rootRef, result !== null);

  const reportHitRects = React.useCallback(() => {
    const root = rootRef.current;
    if (!root) return;
    const rects = Array.from(root.querySelectorAll<HTMLElement>("[data-buddy-hit]")).map((element) => {
      const rect = element.getBoundingClientRect();
      return { x: rect.left, y: rect.top, width: rect.width, height: rect.height };
    });
    void invoke("buddy_set_card_hit_rects", { rects }).catch(() => {});
  }, []);

  React.useEffect(() => {
    reportHitRects();
    const root = rootRef.current;
    if (!root) return;
    const observer = new MutationObserver(reportHitRects);
    observer.observe(root, { childList: true, subtree: true, attributes: true });
    window.addEventListener("resize", reportHitRects);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", reportHitRects);
    };
  }, [reportHitRects]);

  React.useEffect(() => {
    reportHitRects();
  }, [result, reportHitRects]);

  React.useEffect(() => {
    let disposed = false;
    const sync = () => {
      if (!disposed) void invoke("buddy_sync_card_hit_test").catch(() => {});
    };
    sync();
    const timer = window.setInterval(sync, 50);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, []);

  const draggingRef = React.useRef(false);

  React.useEffect(() => {
    let disposed = false;
    let settleTimer = 0;
    const unlistenPromise = getCurrentWindow().onMoved(() => {
      if (disposed || !draggingRef.current) return;
      window.clearTimeout(settleTimer);
      settleTimer = window.setTimeout(() => {
        draggingRef.current = false;
        void invoke("buddy_remember_card_position").catch(() => {});
      }, 180);
    });
    return () => {
      disposed = true;
      window.clearTimeout(settleTimer);
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  const startDrag = React.useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    if ((event.target as HTMLElement).closest("button")) return;
    event.preventDefault();
    draggingRef.current = true;
    void getCurrentWindow()
      .startDragging()
      .then(() => {
        window.setTimeout(() => {
          if (!draggingRef.current) return;
          draggingRef.current = false;
          void invoke("buddy_remember_card_position").catch(() => {});
        }, 220);
      })
      .catch(() => {
        draggingRef.current = false;
      });
  }, []);

  const playSpeech = React.useCallback(async (text: string, stopFirst = false) => {
    setError(null);
    try {
      if (stopFirst) {
        await invoke("buddy_stop_speaking");
      }
      await speakWithFallback(text);
    } catch (speechError) {
      setError(speechError instanceof Error ? speechError.message : String(speechError));
    }
  }, []);

  React.useEffect(() => {
    let disposed = false;
    const apply = (next: BuddyResultDto | null) => {
      if (disposed || !next) return;
      setResult(next);
      if (spokenTextRef.current !== next.speech) {
        spokenTextRef.current = next.speech;
        void playSpeech(next.speech);
      }
    };
    void invoke<BuddyResultDto | null>("buddy_current_result")
      .then(apply)
      .catch(() => {});
    const unlistenPromise = listen<BuddyResultDto>("buddy-result", ({ payload }) => apply(payload));
    return () => {
      disposed = true;
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [playSpeech]);

  const closeCard = React.useCallback(() => {
    void invoke("buddy_close_card").catch(() => {
      void getCurrentWindow().close().catch(() => {});
    });
  }, []);

  const reselect = React.useCallback(() => {
    setError(null);
    void invoke("buddy_start_capture").catch((startError) => {
      setError(startError instanceof Error ? startError.message : String(startError));
    });
  }, []);

  React.useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        closeCard();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [closeCard]);

  const entry = result?.entry ?? null;
  const found = Boolean(result?.found && entry);
  const platform = result?.platform ?? null;
  const platformKnown = Boolean(platform?.known);
  const platformName = platform?.name?.trim() || "WorkBuddy";
  const detectedApp =
    platform?.appName?.trim() || platform?.appId?.trim() || platform?.name?.trim() || "未知软件";
  const appLabel = platformKnown ? platformName : detectedApp;
  const headerApp =
    result && appLabel && appLabel !== "指路球" ? `指路球 · ${appLabel}` : "指路球";

  return (
    <div className="buddy-card-root" ref={rootRef}>
      <style>{`
        html, body, #root { margin: 0; padding: 0; background: transparent; overflow: hidden; }
        .buddy-card-root {
          width: 100%; box-sizing: border-box; background: #fff; color: #1c1917; border-radius: 18px;
          border: 1px solid rgba(28,25,23,.08); padding: 14px 17px 12px;
          font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", sans-serif;
          font-size: 13px; line-height: 1.45; text-align: left;
          box-shadow: inset 0 0 0 1px rgba(255,255,255,.6);
        }
        .buddy-card-root * { box-sizing: border-box; }
        .bc-head { display: flex; align-items: center; gap: 6px; cursor: grab; user-select: none; touch-action: none; }
        .bc-head:active { cursor: grabbing; }
        .bc-head button { cursor: pointer; }
        .bc-grip { width: 10px; height: 16px; flex: none; color: #a8a29e; opacity: .75; }
        .bc-mark { width: 8px; height: 8px; border-radius: 50%; background: #f5a524; box-shadow: 0 0 0 3px #fdeccd; margin-right: 2px; flex: none; }
        .bc-app { font-size: 10.5px; font-weight: 650; color: #57534e; letter-spacing: .02em; }
        .bc-pill { font-size: 9.5px; font-weight: 650; color: #9a5a08; background: #fdf1dc; border-radius: 999px; padding: 3px 7px; white-space: nowrap; }
        .bc-pill.warn { color: #9a3412; background: #ffedd5; }
        .bc-pill.local { color: #3f6212; background: #ecfccb; }
        .bc-x { margin-left: auto; width: 24px; height: 24px; border: 0; background: transparent; color: #a8a29e; font-size: 17px; line-height: 1; cursor: pointer; border-radius: 50%; padding: 0; display: inline-flex; align-items: center; justify-content: center; }
        .bc-x:hover { background: #f5f4f1; color: #57534e; }
        .bc-title { display: flex; align-items: center; gap: 8px; margin-top: 9px; flex-wrap: wrap; }
        .bc-title h2 { margin: 0; font-size: 22px; line-height: 1.2; font-weight: 750; letter-spacing: -.01em; color: #171412; }
        .bc-cat { font-size: 9.5px; color: #78716c; background: #f5f4f1; border: 1px solid #eceae5; border-radius: 6px; padding: 2px 6px; white-space: nowrap; }
        .bc-summary { margin: 7px 0 0; font-size: 13.5px; line-height: 1.55; color: #292524; font-weight: 500; }
        .bc-label { margin: 12px 0 6px; font-size: 10px; font-weight: 700; color: #a8a29e; letter-spacing: .12em; }
        .bc-steps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
        .bc-steps li { display: flex; gap: 8px; align-items: flex-start; font-size: 12.5px; line-height: 1.5; color: #3f3a35; }
        .bc-num { flex: none; width: 17px; height: 17px; border-radius: 50%; background: #fff2da; color: #b45f06; font-size: 9.5px; font-weight: 750; display: flex; align-items: center; justify-content: center; margin-top: 1px; }
        .bc-eg { background: #fff7e8; border-left: 3px solid #f5a524; border-radius: 7px; padding: 8px 10px; font-size: 12.5px; line-height: 1.55; color: #5c3d14; }
        .bc-tip { display: flex; gap: 6px; margin-top: 9px; font-size: 11px; line-height: 1.5; color: #78716c; }
        .bc-tip b { flex: none; color: #a16207; font-weight: 650; }
        .bc-foot { display: flex; align-items: center; gap: 7px; margin-top: 12px; padding-top: 10px; border-top: 1px solid #f2efea; flex-wrap: wrap; }
        .bc-btn { font: inherit; font-size: 11.5px; font-weight: 600; border-radius: 999px; padding: 6px 12px; cursor: pointer; border: 1px solid transparent; display: inline-flex; align-items: center; gap: 5px; white-space: nowrap; }
        .bc-btn.primary { background: #1c1917; color: #fff; }
        .bc-btn.primary:hover { background: #2d2925; }
        .bc-btn.ghost { background: transparent; color: #57534e; border-color: #e7e5e4; }
        .bc-btn.ghost:hover { background: #faf9f7; }
        .bc-btn:disabled { opacity: .55; cursor: default; }
        .bc-btn:focus-visible, .bc-x:focus-visible { outline: 2px solid #f5a524; outline-offset: 2px; }
        .bc-spk { width: 12px; height: 12px; display: inline-block; }
        .bc-source { margin-top: 7px; font-size: 9.5px; color: #b0aaa2; }
        .bc-error { margin-top: 8px; font-size: 11px; color: #b42318; background: #fef3f2; border-radius: 7px; padding: 6px 8px; line-height: 1.45; }
        .bc-ocr { margin-top: 10px; background: #f7f6f3; border: 1px solid #efede8; border-radius: 9px; padding: 8px 10px; font-size: 11.5px; color: #57534e; line-height: 1.55; word-break: break-word; }
        .bc-ocr span { display: block; font-size: 9.5px; font-weight: 700; color: #a8a29e; letter-spacing: .08em; margin-bottom: 2px; }
        .bc-unknown-title { margin: 10px 0 0; font-size: 19px; line-height: 1.3; font-weight: 750; color: #171412; }
        .bc-unknown-text { margin: 8px 0 0; font-size: 12.5px; line-height: 1.6; color: #44403c; }
        .bc-context { margin-top: 10px; display: flex; flex-direction: column; gap: 5px; background: #f7f6f3; border: 1px solid #efede8; border-radius: 9px; padding: 8px 10px; }
        .bc-context div { display: flex; gap: 8px; align-items: baseline; min-width: 0; }
        .bc-context span { flex: none; width: 64px; font-size: 9.5px; font-weight: 700; color: #a8a29e; letter-spacing: .08em; }
        .bc-context b { font-size: 11.5px; font-weight: 600; color: #44403c; overflow-wrap: anywhere; }
        .bc-unknown-actions { display: flex; gap: 7px; margin-top: 12px; flex-wrap: wrap; }
        .bc-loading { min-height: 120px; display: flex; align-items: center; justify-content: center; color: #78716c; font-size: 12px; }
      `}</style>

      {!result ? (
        <div className="bc-loading">正在看图…</div>
      ) : found && entry ? (
        <>
          <div className="bc-head" data-buddy-hit onPointerDown={startDrag} title="按住这里拖动面板">
            <svg className="bc-grip" viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
              <circle cx="2.5" cy="3.5" r="1.2" /><circle cx="7.5" cy="3.5" r="1.2" />
              <circle cx="2.5" cy="8" r="1.2" /><circle cx="7.5" cy="8" r="1.2" />
              <circle cx="2.5" cy="12.5" r="1.2" /><circle cx="7.5" cy="12.5" r="1.2" />
            </svg>
            <span className="bc-mark" />
            <span className="bc-app">{headerApp}</span>
            {result.confidence != null && <span className="bc-pill">知识库 {result.confidence}%</span>}
            <button type="button" className="bc-x" data-buddy-hit onClick={closeCard} title="关闭" aria-label="关闭">×</button>
          </div>
          <div className="bc-title">
            <h2>{entry.title}</h2>
            <span className="bc-cat">{entry.category}</span>
          </div>
          <p className="bc-summary">{entry.summary}</p>

          <div className="bc-label">怎么用</div>
          <ol className="bc-steps">
            {entry.steps.map((step, index) => (
              <li key={index}>
                <span className="bc-num">{index + 1}</span>
                <span>{step}</span>
              </li>
            ))}
          </ol>

          <div className="bc-label">举个例子</div>
          <div className="bc-eg">{entry.example}</div>
          <div className="bc-tip"><b>小提示</b><span>{entry.tip}</span></div>

          <div className="bc-foot">
            <button
              type="button"
              className="bc-btn primary"
              data-buddy-hit
              onClick={() => void playSpeech(result.speech, true)}
            >
              <svg className="bc-spk" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg">
                <path d="M2 6h2.4L8 3v10L4.4 10H2z" fill="currentColor" />
                <path d="M10.6 5.4a3.6 3.6 0 010 5.2M12.4 3.6a6.2 6.2 0 010 8.8" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
              </svg>
              再听一遍
            </button>
            <button type="button" className="bc-btn ghost" data-buddy-hit onClick={reselect}>换一个按钮</button>
          </div>
          {error && <div className="bc-error">{error}</div>}
          <div className="bc-source">{result.sourceNote}</div>
        </>
      ) : platformKnown ? (
        <>
          <div className="bc-head" data-buddy-hit onPointerDown={startDrag} title="按住这里拖动面板">
            <svg className="bc-grip" viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
              <circle cx="2.5" cy="3.5" r="1.2" /><circle cx="7.5" cy="3.5" r="1.2" />
              <circle cx="2.5" cy="8" r="1.2" /><circle cx="7.5" cy="8" r="1.2" />
              <circle cx="2.5" cy="12.5" r="1.2" /><circle cx="7.5" cy="12.5" r="1.2" />
            </svg>
            <span className="bc-mark" />
            <span className="bc-app">{headerApp}</span>
            <span className="bc-pill warn">没认出来</span>
            <button type="button" className="bc-x" data-buddy-hit onClick={closeCard} title="关闭" aria-label="关闭">×</button>
          </div>
          <h2 className="bc-unknown-title">这个区域我没认出来</h2>
          <div className="bc-ocr"><span>看到的文字</span>{result.ocrText.trim() || "（没有识别到文字）"}</div>
          <p className="bc-unknown-text">试试框住按钮上的文字再选一次；如果这个按钮确实在 {platformName} 里，把它截图发给我，我来补进知识库。</p>
          <div className="bc-unknown-actions">
            <button type="button" className="bc-btn primary" data-buddy-hit onClick={reselect}>重新选区</button>
            <button type="button" className="bc-btn ghost" data-buddy-hit onClick={closeCard}>关闭</button>
          </div>
          {error && <div className="bc-error">{error}</div>}
          <div className="bc-source">{result.sourceNote}</div>
        </>
      ) : (
        <>
          <div className="bc-head" data-buddy-hit onPointerDown={startDrag} title="按住这里拖动面板">
            <svg className="bc-grip" viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
              <circle cx="2.5" cy="3.5" r="1.2" /><circle cx="7.5" cy="3.5" r="1.2" />
              <circle cx="2.5" cy="8" r="1.2" /><circle cx="7.5" cy="8" r="1.2" />
              <circle cx="2.5" cy="12.5" r="1.2" /><circle cx="7.5" cy="12.5" r="1.2" />
            </svg>
            <span className="bc-mark" />
            <span className="bc-app">{headerApp}</span>
            <span className="bc-pill warn">尚未适配</span>
            <button type="button" className="bc-x" data-buddy-hit onClick={closeCard} title="关闭" aria-label="关闭">×</button>
          </div>
          <h2 className="bc-unknown-title">当前软件还没适配</h2>
          <div className="bc-context">
            <div><span>识别到的软件</span><b>{detectedApp}</b></div>
            {platform?.windowTitle?.trim() && (
              <div><span>窗口</span><b>{platform.windowTitle.trim()}</b></div>
            )}
          </div>
          <p className="bc-unknown-text">目前只为 WorkBuddy 准备了按钮知识库，不会把这里的按钮硬套成 WorkBuddy 的知识。想支持这个软件的话，把界面截图和想解释的按钮发给我。</p>
          <div className="bc-unknown-actions">
            <button type="button" className="bc-btn primary" data-buddy-hit onClick={reselect}>重新选区</button>
            <button type="button" className="bc-btn ghost" data-buddy-hit onClick={closeCard}>关闭</button>
          </div>
          {error && <div className="bc-error">{error}</div>}
          <div className="bc-source">{result.sourceNote}</div>
        </>
      )}
    </div>
  );
}
