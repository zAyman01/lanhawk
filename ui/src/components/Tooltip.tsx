import { cloneElement, isValidElement, useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { placeTooltip, type TooltipSide } from "../tooltipLogic";

interface Props {
  content: string | null | undefined;
  side?: TooltipSide;
  /** When true, shows only if the trigger text is actually truncated. */
  overflowOnly?: boolean;
  children: React.ReactElement<Record<string, unknown>>;
}

const OPEN_DELAY_MS = 280;
const CLOSE_DELAY_MS = 90;

/**
 * Accessible custom Tooltip rendered via `popover="manual"` so it floats in the
 * Top Layer above native <dialog> modals and escapes overflow-hidden parents.
 */
export function Tooltip({ content, side = "top", overflowOnly = false, children }: Props) {
  const tipId = useId();
  const triggerRef = useRef<HTMLElement | null>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const openTimer = useRef<number | undefined>(undefined);
  const closeTimer = useRef<number | undefined>(undefined);
  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState({ top: -9999, left: -9999 });

  const hide = useCallback(() => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    const pop = popRef.current;
    if (pop && pop.matches(":popover-open")) {
      pop.hidePopover();
    }
    setOpen(false);
  }, []);

  const showNow = useCallback(() => {
    if (!content) return;
    const el = triggerRef.current;
    if (!el) return;
    if (overflowOnly && el.scrollWidth <= el.clientWidth + 1) return;
    window.clearTimeout(closeTimer.current);
    const pop = popRef.current;
    if (pop && !pop.matches(":popover-open")) {
      pop.showPopover();
    }
    setOpen(true);
  }, [content, overflowOnly]);

  const scheduleOpen = useCallback(() => {
    window.clearTimeout(closeTimer.current);
    window.clearTimeout(openTimer.current);
    openTimer.current = window.setTimeout(showNow, OPEN_DELAY_MS);
  }, [showNow]);

  const scheduleClose = useCallback(() => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(hide, CLOSE_DELAY_MS);
  }, [hide]);

  // Measure and place once the popover is open in the Top Layer.
  useLayoutEffect(() => {
    if (!open) return;
    const trigger = triggerRef.current;
    const pop = popRef.current;
    if (!trigger || !pop) return;
    const tRect = trigger.getBoundingClientRect();
    const pRect = pop.getBoundingClientRect();
    const next = placeTooltip(
      tRect,
      { width: pRect.width || 120, height: pRect.height || 28 },
      { width: window.innerWidth, height: window.innerHeight },
      side,
    );
    setCoords({ top: next.top, left: next.left });
  }, [open, content, side]);

  // Dismiss on Escape without closing a parent modal or detail drawer.
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        hide();
      }
    };
    const onScroll = () => hide();
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [open, hide]);

  useEffect(() => {
    if (!content) hide();
  }, [content, hide]);

  useEffect(
    () => () => {
      window.clearTimeout(openTimer.current);
      window.clearTimeout(closeTimer.current);
    },
    [],
  );

  if (!isValidElement(children)) {
    return children;
  }

  const childProps = children.props;
  const existingRef = (children as unknown as { ref?: React.Ref<HTMLElement> }).ref;
  const setRef = (node: HTMLElement | null) => {
    triggerRef.current = node;
    if (typeof existingRef === "function") existingRef(node);
    else if (existingRef && typeof existingRef === "object") {
      (existingRef as React.MutableRefObject<HTMLElement | null>).current = node;
    }
  };

  const describedBy = open && content
    ? [childProps["aria-describedby"] as string | undefined, tipId].filter(Boolean).join(" ")
    : (childProps["aria-describedby"] as string | undefined);

  const call = (name: string, mine: (e: unknown) => void) => (e: unknown) => {
    const prev = childProps[name];
    if (typeof prev === "function") (prev as (ev: unknown) => void)(e);
    mine(e);
  };

  return (
    <>
      {cloneElement(children, {
        ref: setRef,
        "aria-describedby": describedBy,
        onPointerEnter: call("onPointerEnter", scheduleOpen),
        onPointerLeave: call("onPointerLeave", scheduleClose),
        onFocus: call("onFocus", showNow),
        onBlur: call("onBlur", hide),
      })}
      <div
        ref={popRef}
        id={tipId}
        role="tooltip"
        popover="manual"
        className="lh-popover pointer-events-none"
        style={{
          position: "fixed",
          top: coords.top,
          left: coords.left,
        }}
      >
        <div
          onPointerEnter={() => window.clearTimeout(closeTimer.current)}
          onPointerLeave={scheduleClose}
          className="pointer-events-auto max-w-xs break-words rounded-md border border-line bg-surface px-2.5 py-1.5 text-xs leading-snug text-fg shadow-popover"
        >
          {content}
        </div>
      </div>
    </>
  );
}
