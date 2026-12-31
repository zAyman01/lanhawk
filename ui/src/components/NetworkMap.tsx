import { useEffect, useMemo, useRef } from "react";
import { AnimatePresence, motion, useReducedMotionConfig } from "framer-motion";
import { Router } from "lucide-react";
import { MAP_MAX, REST_MS, layout, pulse, type Place } from "../mapLayout";
import { duration, ease } from "../motion";
import { useColors } from "../prefs";
import { useRouter } from "../router";
import { deviceAt, displayName } from "../devices";
import type { Device } from "../types";
import { cssVar } from "./Chart";
import { DeviceIcon } from "./DeviceIcon";
import { cardSurface } from "./Page";
import { Tooltip } from "./Tooltip";

const HEIGHT = 520;
/** Room for a node and its name at the edge. */
const PAD_X = 56;
const PAD_Y = 40;
/**
 * Pause before the next frame is asked for. The links move slowly: about 30
 * frames a second look the same, and a fast screen is not woken for each of its own.
 */
const PAUSE_MS = 26;
const PULSE_MS = 3200;

/**
 * Online devices around the router. A canvas behind draws the links and their
 * pulses; the nodes are real buttons, so keyboard and screen readers work.
 */
export function NetworkMap({
  devices,
  selectedId,
  empty,
  onOpen,
}: {
  devices: Device[];
  selectedId: number | null;
  /** Shown when there is no online device to draw. */
  empty: React.ReactNode;
  onOpen: (id: number) => void;
}) {
  const router = useRouter();
  const hub =
    deviceAt(devices, router?.gateway ?? null) ?? devices.find((d) => d.online && d.device_type === "router");
  // Sorted by id: a device keeps its place while others come and go after it.
  const online = useMemo(
    () => devices.filter((d) => d.online && d.id !== hub?.id).sort((a, b) => a.id - b.id),
    [devices, hub?.id],
  );
  const ids = online.map((d) => d.id).join(",");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const places = useMemo(() => layout(online.map((d) => d.id)), [ids]);
  const byId = new Map(online.map((d) => [d.id, d]));
  const more = online.length - MAP_MAX;

  return (
    <div className={`relative overflow-hidden ${cardSurface}`} style={{ height: HEIGHT }}>
      <Links places={places} />
      <div className="absolute" style={{ inset: `${PAD_Y}px ${PAD_X}px` }}>
        <Node x={0} y={0}>
          <button
            type="button"
            disabled={!hub}
            onClick={() => hub && onOpen(hub.id)}
            className="grid size-16 place-items-center rounded-2xl border border-accent/50 bg-surface-2 text-accent"
            aria-label={hub ? `Router: ${displayName(hub)}` : "Router"}
          >
            <Router className="size-7" aria-hidden />
          </button>
        </Node>
        <ul aria-label="Online devices">
          <AnimatePresence>
            {places.map((p) => {
              const d = byId.get(p.id);
              if (!d) return null;
              return (
                <Node key={p.id} x={p.x} y={p.y} as="li">
                  <Tooltip content={`${displayName(d)}${d.ip ? ` (${d.ip})` : ""}`}>
                    <button
                      type="button"
                      onClick={() => onOpen(d.id)}
                      aria-pressed={selectedId === d.id}
                      className="group flex w-24 flex-col items-center gap-1 rounded-lg text-xs"
                    >
                      <span
                        className={`grid place-items-center rounded-full border bg-surface-2 group-hover:border-accent group-hover:text-accent ${
                          places.length > 32 ? "size-8" : "size-10"
                        } ${selectedId === d.id ? "border-accent text-accent" : "border-line"}`}
                      >
                        <DeviceIcon type={d.device_type} className="size-4" />
                      </span>
                      {places.length <= 32 && (
                        <span className="max-w-full truncate text-muted group-hover:text-fg">{displayName(d)}</span>
                      )}
                      {places.length > 32 && <span className="sr-only">{displayName(d)}</span>}
                    </button>
                  </Tooltip>
                </Node>
              );
            })}
          </AnimatePresence>
        </ul>
      </div>
      {online.length === 0 && (
        <div className="absolute inset-x-0 bottom-6 flex flex-col items-center gap-2 text-sm text-muted">{empty}</div>
      )}
      {more > 0 && (
        <p className="absolute right-4 bottom-3 text-sm text-muted">{more} more in the list</p>
      )}
    </div>
  );
}

/** Centres its child on a -1..1 position of the parent box. */
function Node({
  x,
  y,
  as = "div",
  children,
}: {
  x: number;
  y: number;
  as?: "div" | "li";
  children: React.ReactNode;
}) {
  const Tag = as === "li" ? motion.li : motion.div;
  const at = { left: `${50 + x * 50}%`, top: `${50 + y * 50}%` };
  return (
    <Tag
      className="absolute"
      style={{ x: "-50%", y: "-50%" }}
      initial={{ opacity: 0, scale: 0.6, ...at }}
      animate={{ opacity: 1, scale: 1, ...at }}
      exit={{ opacity: 0, scale: 0.6 }}
      transition={{ duration: duration.slow, ease }}
    >
      {children}
    </Tag>
  );
}

/**
 * Lines from the router to each device, with a dot travelling along each. A
 * window that is only left open does not keep the graphics card busy.
 */
function Links({ places }: { places: Place[] }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const reduce = useReducedMotionConfig();
  const colors = useColors();

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext("2d");
    if (!el || !ctx) return;
    const line = cssVar("--border");
    const accent = cssVar("--accent");
    let frame = 0;
    let pause = 0;
    let since = 0;
    let used = 0;
    let resting = true;

    const draw = (t: number) => {
      const { clientWidth: w, clientHeight: h } = el;
      const dpr = window.devicePixelRatio || 1;
      if (el.width !== Math.round(w * dpr) || el.height !== Math.round(h * dpr)) {
        el.width = Math.round(w * dpr);
        el.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      const [cx, cy] = [w / 2, h / 2];
      const [rx, ry] = [w / 2 - PAD_X, h / 2 - PAD_Y];
      ctx.strokeStyle = line;
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (const p of places) {
        ctx.moveTo(cx, cy);
        ctx.lineTo(cx + p.x * rx, cy + p.y * ry);
      }
      ctx.stroke();
      const strength = resting ? 0 : pulse(t, since, used);
      if (strength === 0) return;
      ctx.fillStyle = accent;
      places.forEach((p, i) => {
        const k = (t / PULSE_MS + i * 0.37) % 1;
        ctx.globalAlpha = Math.sin(k * Math.PI) * 0.9 * strength;
        ctx.beginPath();
        ctx.arc(cx + p.x * rx * k, cy + p.y * ry * k, 2, 0, 2 * Math.PI);
        ctx.fill();
      });
      ctx.globalAlpha = 1;
    };

    // The browser pauses animation frames while the window is hidden.
    const loop = (t: number) => {
      draw(t);
      resting = t - used >= REST_MS;
      if (!resting) pause = window.setTimeout(() => (frame = requestAnimationFrame(loop)), PAUSE_MS);
    };
    const use = () => {
      used = performance.now();
      if (!resting) return;
      resting = false;
      since = used;
      frame = requestAnimationFrame(loop);
    };
    const resize = new ResizeObserver(() => draw(performance.now()));
    resize.observe(el);
    const uses = ["pointermove", "keydown"] as const;
    if (!reduce && places.length > 0) {
      // The page was opened just now, or a device came or went.
      use();
      for (const e of uses) window.addEventListener(e, use);
    }
    return () => {
      for (const e of uses) window.removeEventListener(e, use);
      clearTimeout(pause);
      cancelAnimationFrame(frame);
      resize.disconnect();
    };
  }, [places, reduce, colors]);

  return <canvas ref={canvas} className="absolute inset-0 size-full" aria-hidden />;
}
