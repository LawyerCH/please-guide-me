import React from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { LogicalPosition } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./guide-ball.css";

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

export function GuideBall() {
  const [busy, setBusy] = React.useState(false);
  const [pressed, setPressed] = React.useState(false);
  const [dragging, setDragging] = React.useState(false);
  const [armed, setArmed] = React.useState(false);
  const rememberRef = React.useRef<Promise<unknown> | null>(null);
  const dragRef = React.useRef<BallDragState | null>(null);

  React.useEffect(() => {
    let disposed = false;
    void invoke<boolean>("guide_is_armed")
      .then((value) => {
        if (!disposed) setArmed(Boolean(value));
      })
      .catch(() => {});
    const unlistenPromise = listen<boolean>("guide-armed", ({ payload }) => {
      if (!disposed) setArmed(Boolean(payload));
    });
    return () => {
      disposed = true;
      void unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  const rememberOrigin = React.useCallback(() => {
    rememberRef.current = invoke("guide_remember_origin").catch(() => {});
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
      .then(() => invoke<boolean>("guide_ball_tap"))
      .then((nextArmed) => {
        setArmed(Boolean(nextArmed));
      })
      .catch((error) => {
        console.error("Guide capture failed", error);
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
          await invoke("guide_remember_ball_position", { x, y });
        })
        .catch((error) => {
          console.error("Guide ball drag failed", error);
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
    void invoke("guide_show_ball_menu").catch((error) => {
      console.error("Guide ball menu failed", error);
    });
  }, []);

  return (
    <div className="guide-ball-root" onContextMenu={openBallMenu}>
      <button
        type="button"
        className={`kiri-guide-ball${pressed ? " pressed" : ""}${dragging ? " dragging" : ""}${armed ? " armed" : ""}`}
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
        <span className="guide-pulse" />
        <span className="guide-glyph">{armed ? "选" : "帮"}</span>
        <span className={`guide-badge${armed ? " armed" : ""}`}>{armed ? "再点" : "?"}</span>
      </button>
    </div>
  );
}
