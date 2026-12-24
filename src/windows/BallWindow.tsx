import React from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { LogicalPosition } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";

const DRAG_THRESHOLD = 5;

type BallDragState = {
  pointerId: number;
  startScreenX: number;
  startScreenY: number;
  origin: Promise<{ x: number; y: number } | null>;
  started: boolean;
  latestX: number;
  latestY: number;
  frame: number;
  pending: Promise<void>;
};

export function BallWindow() {
  const [busy, setBusy] = React.useState(false);
  const [pressed, setPressed] = React.useState(false);
  const [dragging, setDragging] = React.useState(false);
  const [armed, setArmed] = React.useState(false);
  const rememberRef = React.useRef<Promise<unknown> | null>(null);
  const dragRef = React.useRef<BallDragState | null>(null);

  React.useEffect(() => {
    let disposed = false;
    void invoke<boolean>("buddy_is_armed")
      .then((value) => {
        if (!disposed) setArmed(Boolean(value));
      })
      .catch(() => {});
    const unlistenPromise = listen<boolean>("buddy-armed", ({ payload }) => {
      if (!disposed) setArmed(Boolean(payload));
    });
    return () => {
      disposed = true;
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  const rememberOrigin = React.useCallback(() => {
    rememberRef.current = invoke("buddy_remember_origin").catch(() => {});
  }, []);

  const moveBall = React.useCallback((state: BallDragState) => {
    state.frame = 0;
    const dx = state.latestX - state.startScreenX;
    const dy = state.latestY - state.startScreenY;
    state.pending = state.pending
      .then(async () => {
        const origin = await state.origin;
        if (!origin) return;
        await getCurrentWindow().setPosition(
          new LogicalPosition(origin.x + dx, origin.y + dy),
        );
      })
      .catch(() => {});
  }, []);

  const triggerTap = React.useCallback(() => {
    if (busy) return;
    setBusy(true);
    setPressed(true);
    window.setTimeout(() => setPressed(false), 180);
    void Promise.resolve(rememberRef.current)
      .then(() => invoke<boolean>("buddy_ball_tap"))
      .then((nextArmed) => {
        setArmed(Boolean(nextArmed));
      })
      .catch((error) => {
        console.error("BuddyGuide capture failed", error);
      })
      .finally(() => {
        window.setTimeout(() => setBusy(false), 360);
      });
  }, [busy]);

  const handlePointerDown = React.useCallback(
    (event: React.PointerEvent<HTMLButtonElement>) => {
      rememberOrigin();
      if (event.button !== 0 || busy) return;
      const win = getCurrentWindow();
      const origin = Promise.all([win.outerPosition(), win.scaleFactor()])
        .then(([position, scale]) => ({
          x: position.x / Math.max(scale, 0.0001),
          y: position.y / Math.max(scale, 0.0001),
        }))
        .catch(() => null);
      dragRef.current = {
        pointerId: event.pointerId,
        startScreenX: event.screenX,
        startScreenY: event.screenY,
        origin,
        started: false,
        latestX: event.screenX,
        latestY: event.screenY,
        frame: 0,
        pending: Promise.resolve(),
      };
      try {
        event.currentTarget.setPointerCapture(event.pointerId);
      } catch {
        // Pointer capture is best-effort; normal pointer events still work.
      }
    },
    [busy, rememberOrigin],
  );

  const handlePointerMove = React.useCallback(
    (event: React.PointerEvent<HTMLButtonElement>) => {
      const state = dragRef.current;
      if (!state || state.pointerId !== event.pointerId) return;
      const dx = event.screenX - state.startScreenX;
      const dy = event.screenY - state.startScreenY;
      if (!state.started) {
        if (Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
        state.started = true;
        setPressed(false);
        setDragging(true);
      }
      event.preventDefault();
      state.latestX = event.screenX;
      state.latestY = event.screenY;
      if (!state.frame) {
        state.frame = window.requestAnimationFrame(() => moveBall(state));
      }
    },
    [moveBall],
  );

  const finishDrag = React.useCallback(
    (event: React.PointerEvent<HTMLButtonElement>, cancelled: boolean) => {
      const state = dragRef.current;
      if (!state || state.pointerId !== event.pointerId) return;
      dragRef.current = null;
      if (state.frame) {
        window.cancelAnimationFrame(state.frame);
        state.frame = 0;
      }
      try {
        event.currentTarget.releasePointerCapture(event.pointerId);
      } catch {
        // The pointer may already be released after a cancelled gesture.
      }
      if (!state.started) {
        // Treat only a press that never moved past the threshold as a tap.
        // Capture is started here instead of in onClick so a drag can never
        // be mistaken for a click, even if the browser still emits click.
        if (!cancelled) triggerTap();
        return;
      }
      if (!cancelled) {
        state.latestX = event.screenX;
        state.latestY = event.screenY;
      }
      setDragging(false);
      const dx = state.latestX - state.startScreenX;
      const dy = state.latestY - state.startScreenY;
      state.pending = state.pending
        .then(async () => {
          const origin = await state.origin;
          if (!origin) return;
          const x = origin.x + dx;
          const y = origin.y + dy;
          await getCurrentWindow().setPosition(new LogicalPosition(x, y));
          await invoke("buddy_remember_ball_position", { x, y });
        })
        .catch((error) => {
          console.error("BuddyGuide ball drag failed", error);
        });
    },
    [triggerTap],
  );

  const handleClick = React.useCallback(
    (event: React.MouseEvent<HTMLButtonElement>) => {
      // Pointer taps are resolved in finishDrag. Only keyboard activation
      // (Enter/Space) arrives as a detail-less click and triggers the same
      // arm-or-capture step here.
      if (event.detail === 0) triggerTap();
    },
    [triggerTap],
  );

  const openBallMenu = React.useCallback((event: React.MouseEvent) => {
    event.preventDefault();
    void invoke("buddy_show_ball_menu").catch((error) => {
      console.error("BuddyGuide ball menu failed", error);
    });
  }, []);

  return (
    <div className="buddy-ball-root" onContextMenu={openBallMenu}>
      <style>{`
        html, body, #root { margin: 0; padding: 0; width: 100%; height: 100%; background: transparent; overflow: hidden; }
        .buddy-ball-root {
          width: 80px; height: 80px; display: flex; align-items: center; justify-content: center;
          background: transparent; user-select: none; -webkit-user-select: none;
        }
        .buddy-ball {
          position: relative; width: 60px; height: 60px; border-radius: 50%; border: 1.5px solid rgba(255,255,255,.55);
          background: radial-gradient(circle at 32% 26%, #FFC66E 0%, #F6A02B 48%, #E27E10 100%);
          color: #fff; font-family: "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", sans-serif;
          font-size: 27px; font-weight: 700; line-height: 1; cursor: grab; padding: 0;
          display: flex; align-items: center; justify-content: center;
          box-shadow: 0 8px 20px rgba(196,106,8,.42), 0 2px 5px rgba(80,40,0,.22), inset 0 1px 0 rgba(255,255,255,.5);
          transition: transform .16s ease, box-shadow .16s ease, filter .16s ease;
          outline: none; -webkit-app-region: no-drag; touch-action: none;
        }
        .buddy-ball:hover { transform: scale(1.06); filter: brightness(1.03); }
        .buddy-ball:active, .buddy-ball.pressed { transform: scale(.95); }
        .buddy-ball.armed {
          background: radial-gradient(circle at 32% 26%, #FFD88A 0%, #F4A62C 50%, #D97706 100%);
          box-shadow: 0 0 0 3px rgba(34,197,94,.78), 0 8px 22px rgba(196,106,8,.38), 0 2px 5px rgba(80,40,0,.22), inset 0 1px 0 rgba(255,255,255,.5);
        }
        .buddy-ball.armed .buddy-pulse { border-color: rgba(34,197,94,.78); animation-duration: 1.35s; }
        .buddy-badge.armed { right: -9px; width: auto; min-width: 28px; padding: 0 4px; border-radius: 999px; font-size: 8px; letter-spacing: .02em; }
        .buddy-ball.dragging, .buddy-ball.dragging:hover {
          cursor: grabbing; transform: scale(.98); filter: none; transition: none;
        }
        .buddy-ball:disabled { cursor: default; opacity: .85; }
        .buddy-glyph { transform: translateY(-1px); text-shadow: 0 1px 1px rgba(120,60,0,.25); pointer-events: none; }
        .buddy-pulse {
          position: absolute; inset: -7px; border-radius: 50%; border: 1.5px solid rgba(245,165,36,.62);
          animation: buddy-pulse 2.4s ease-out infinite; pointer-events: none;
        }
        .buddy-badge {
          position: absolute; right: -1px; bottom: 1px; width: 16px; height: 16px; border-radius: 50%;
          background: #1c1917; border: 2px solid #fff; display: flex; align-items: center; justify-content: center;
          font-size: 8.5px; font-weight: 700; color: #fff; box-sizing: border-box; pointer-events: none;
        }
        @keyframes buddy-pulse {
          0% { transform: scale(.92); opacity: .85; }
          70% { transform: scale(1.22); opacity: 0; }
          100% { transform: scale(1.22); opacity: 0; }
        }
        @media (prefers-reduced-motion: reduce) { .buddy-pulse { animation: none; opacity: .5; } .buddy-ball { transition: none; } }
      `}</style>
      <button
        type="button"
        className={`buddy-ball${pressed ? " pressed" : ""}${dragging ? " dragging" : ""}${armed ? " armed" : ""}`}
        title={armed ? "已待命：切到目标软件后再点一次开始选区（右键取消待命，Esc 也可取消）" : "点我，帮你认按钮（按住拖动，右键打开菜单）"}
        aria-label={armed ? "已待命，切到目标软件后再点一次开始选区；右键或 Esc 取消待命" : "点我，帮你认按钮；按住可拖动，右键打开菜单"}
        data-armed={armed ? "true" : "false"}
        disabled={busy}
        onPointerEnter={rememberOrigin}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={(event) => finishDrag(event, false)}
        onPointerCancel={(event) => finishDrag(event, true)}
        onClick={handleClick}
      >
        <span className="buddy-pulse" />
        <span className="buddy-glyph">{armed ? "选" : "帮"}</span>
        <span className={`buddy-badge${armed ? " armed" : ""}`}>{armed ? "再点" : "?"}</span>
      </button>
    </div>
  );
}
