import React from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize } from "@tauri-apps/api/dpi";
import type { GuideResultDto } from "./types";
import "./guide-card.css";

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
          if (ready) return invoke("guide_sync_card_height", { height: clamped });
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
  return invoke<void>("guide_speak", { text }).catch((error) => {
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

export function GuideCard() {
  const [result, setResult] = React.useState<GuideResultDto | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const spokenTextRef = React.useRef<string>("");
  const rootRef = React.useRef<HTMLDivElement | null>(null);
  useWindowHeight(rootRef, result !== null);

  const reportHitRects = React.useCallback(() => {
    const root = rootRef.current;
    if (!root) return;
    const rects = Array.from(root.querySelectorAll<HTMLElement>("[data-guide-hit]")).map((element) => {
      const rect = element.getBoundingClientRect();
      return { x: rect.left, y: rect.top, width: rect.width, height: rect.height };
    });
    void invoke("guide_set_card_hit_rects", { rects }).catch(() => {});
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
      if (!disposed) void invoke("guide_sync_card_hit_test").catch(() => {});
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
        void invoke("guide_remember_card_position").catch(() => {});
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
          void invoke("guide_remember_card_position").catch(() => {});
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
        await invoke("guide_stop_speaking");
      }
      await speakWithFallback(text);
    } catch (speechError) {
      setError(speechError instanceof Error ? speechError.message : String(speechError));
    }
  }, []);

  React.useEffect(() => {
    let disposed = false;
    const apply = (next: GuideResultDto | null) => {
      if (disposed || !next) return;
      setResult(next);
      if (spokenTextRef.current !== next.speech) {
        spokenTextRef.current = next.speech;
        void playSpeech(next.speech);
      }
    };
    void invoke<GuideResultDto | null>("guide_current_result")
      .then(apply)
      .catch(() => {});
    const unlistenPromise = listen<GuideResultDto>("guide-result", ({ payload }) => apply(payload));
    return () => {
      disposed = true;
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, [playSpeech]);

  const closeCard = React.useCallback(() => {
    void invoke("guide_close_card").catch(() => {
      void getCurrentWindow().close().catch(() => {});
    });
  }, []);

  const reselect = React.useCallback(() => {
    setError(null);
    void invoke("guide_start_capture").catch((startError) => {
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
  const platformName = platform?.name?.trim() || "这个软件";
  const detectedApp =
    platform?.appName?.trim() || platform?.appId?.trim() || platform?.name?.trim() || "未知软件";
  const appLabel = platformKnown ? platformName : detectedApp;
  const headerApp =
    result && appLabel && appLabel !== "指路球" ? `指路球 · ${appLabel}` : "指路球";

  return (
    <div className="guide-card-root" ref={rootRef}>

      {!result ? (
        <div className="bc-loading">正在看图…</div>
      ) : found && entry ? (
        <>
          <div className="bc-head" data-guide-hit onPointerDown={startDrag} title="按住这里拖动面板">
            <svg className="bc-grip" viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
              <circle cx="2.5" cy="3.5" r="1.2" /><circle cx="7.5" cy="3.5" r="1.2" />
              <circle cx="2.5" cy="8" r="1.2" /><circle cx="7.5" cy="8" r="1.2" />
              <circle cx="2.5" cy="12.5" r="1.2" /><circle cx="7.5" cy="12.5" r="1.2" />
            </svg>
            <span className="bc-mark" />
            <span className="bc-app">{headerApp}</span>
            {result.confidence != null && <span className="bc-pill">知识库 {result.confidence}%</span>}
            <button type="button" className="kiri-bc-x bc-x" data-guide-hit onClick={closeCard} title="关闭" aria-label="关闭">×</button>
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
              className="kiri-bc-btn bc-btn primary"
              data-guide-hit
              onClick={() => void playSpeech(result.speech, true)}
            >
              <svg className="bc-spk" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg">
                <path d="M2 6h2.4L8 3v10L4.4 10H2z" fill="currentColor" />
                <path d="M10.6 5.4a3.6 3.6 0 010 5.2M12.4 3.6a6.2 6.2 0 010 8.8" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
              </svg>
              再听一遍
            </button>
            <button type="button" className="kiri-bc-btn bc-btn ghost" data-guide-hit onClick={reselect}>换一个按钮</button>
          </div>
          {error && <div className="bc-error">{error}</div>}
          <div className="bc-source">{result.sourceNote}</div>
        </>
      ) : platformKnown ? (
        <>
          <div className="bc-head" data-guide-hit onPointerDown={startDrag} title="按住这里拖动面板">
            <svg className="bc-grip" viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
              <circle cx="2.5" cy="3.5" r="1.2" /><circle cx="7.5" cy="3.5" r="1.2" />
              <circle cx="2.5" cy="8" r="1.2" /><circle cx="7.5" cy="8" r="1.2" />
              <circle cx="2.5" cy="12.5" r="1.2" /><circle cx="7.5" cy="12.5" r="1.2" />
            </svg>
            <span className="bc-mark" />
            <span className="bc-app">{headerApp}</span>
            <span className="bc-pill warn">没认出来</span>
            <button type="button" className="kiri-bc-x bc-x" data-guide-hit onClick={closeCard} title="关闭" aria-label="关闭">×</button>
          </div>
          <h2 className="bc-unknown-title">这个区域我没认出来</h2>
          <div className="bc-ocr"><span>看到的文字</span>{result.ocrText.trim() || "（没有识别到文字）"}</div>
          <p className="bc-unknown-text">试试框住按钮上的文字再选一次；如果这个按钮确实在 {platformName} 里，把它截图发给我，我来补进知识库。</p>
          <div className="bc-unknown-actions">
            <button type="button" className="kiri-bc-btn bc-btn primary" data-guide-hit onClick={reselect}>重新选区</button>
            <button type="button" className="kiri-bc-btn bc-btn ghost" data-guide-hit onClick={closeCard}>关闭</button>
          </div>
          {error && <div className="bc-error">{error}</div>}
          <div className="bc-source">{result.sourceNote}</div>
        </>
      ) : (
        <>
          <div className="bc-head" data-guide-hit onPointerDown={startDrag} title="按住这里拖动面板">
            <svg className="bc-grip" viewBox="0 0 10 16" fill="currentColor" aria-hidden="true">
              <circle cx="2.5" cy="3.5" r="1.2" /><circle cx="7.5" cy="3.5" r="1.2" />
              <circle cx="2.5" cy="8" r="1.2" /><circle cx="7.5" cy="8" r="1.2" />
              <circle cx="2.5" cy="12.5" r="1.2" /><circle cx="7.5" cy="12.5" r="1.2" />
            </svg>
            <span className="bc-mark" />
            <span className="bc-app">{headerApp}</span>
            <span className="bc-pill warn">尚未适配</span>
            <button type="button" className="kiri-bc-x bc-x" data-guide-hit onClick={closeCard} title="关闭" aria-label="关闭">×</button>
          </div>
          <h2 className="bc-unknown-title">当前软件还没适配</h2>
          <div className="bc-context">
            <div><span>识别到的软件</span><b>{detectedApp}</b></div>
            {platform?.windowTitle?.trim() && (
              <div><span>窗口</span><b>{platform.windowTitle.trim()}</b></div>
            )}
          </div>
          <p className="bc-unknown-text">目前还没有为这个软件准备按钮知识库，不会把这里的按钮硬套成其它软件的知识。想支持这个软件的话，把界面截图和想解释的按钮发给我。</p>
          <div className="bc-unknown-actions">
            <button type="button" className="kiri-bc-btn bc-btn primary" data-guide-hit onClick={reselect}>重新选区</button>
            <button type="button" className="kiri-bc-btn bc-btn ghost" data-guide-hit onClick={closeCard}>关闭</button>
          </div>
          {error && <div className="bc-error">{error}</div>}
          <div className="bc-source">{result.sourceNote}</div>
        </>
      )}
    </div>
  );
}
