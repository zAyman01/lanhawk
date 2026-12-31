import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Check, ChevronDown } from "lucide-react";
import {
  edgeOptionIndex,
  nextOptionIndex,
  positionMenu,
  typeaheadOptionIndex,
  type MenuPosition,
} from "../selectLogic";
import { field } from "./Page";

export interface SelectOption<T> {
  value: T;
  label: string;
  disabled?: boolean;
}

interface Props<T> {
  id?: string;
  value: T;
  options: readonly SelectOption<T>[];
  placeholder?: string;
  disabled?: boolean;
  className?: string;
  "aria-label"?: string;
  onChange: (value: T) => void;
}

/**
 * Zero-dependency accessible Select rendered via the HTML Popover API so its
 * listbox sits in the Top Layer above native <dialog> modals and never clips
 * inside overflow-auto containers.
 */
export function Select<T>({
  id,
  value,
  options,
  placeholder = "Choose…",
  disabled = false,
  className = "",
  "aria-label": ariaLabel,
  onChange,
}: Props<T>) {
  const listId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  const optionRefs = useRef<(HTMLDivElement | null)[]>([]);
  const typeBuffer = useRef("");
  const typeTimer = useRef<number | undefined>(undefined);

  const [open, setOpen] = useState(false);
  const selectedIndex = options.findIndex((o) => Object.is(o.value, value));
  const [activeIndex, setActiveIndex] = useState(selectedIndex);
  const [pos, setPos] = useState<MenuPosition>({
    top: 0,
    left: 0,
    minWidth: 160,
    maxHeight: 256,
    placement: "bottom",
  });

  const updatePosition = useCallback(() => {
    const trigger = triggerRef.current;
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    const estimated = Math.min(options.length * 34 + 8, 256);
    setPos(
      positionMenu(
        rect,
        estimated,
        { width: window.innerWidth, height: window.innerHeight },
      ),
    );
  }, [options.length]);

  const closeMenu = useCallback((restoreFocus = false) => {
    const pop = popoverRef.current;
    if (pop && pop.matches(":popover-open")) {
      pop.hidePopover();
    }
    setOpen(false);
    if (restoreFocus) triggerRef.current?.focus();
  }, []);

  const openMenu = useCallback(
    (initial?: number) => {
      if (disabled || options.length === 0) return;
      updatePosition();
      const pop = popoverRef.current;
      if (pop && !pop.matches(":popover-open")) {
        pop.showPopover();
      }
      setActiveIndex(initial ?? (selectedIndex >= 0 ? selectedIndex : 0));
      setOpen(true);
    },
    [disabled, options.length, selectedIndex, updatePosition],
  );

  // Sync open state when native light-dismiss (outside click / Escape) closes the popover.
  useEffect(() => {
    const pop = popoverRef.current;
    if (!pop) return;
    const onToggle = (e: Event) => {
      const te = e as ToggleEvent;
      if (te.newState === "closed") {
        setOpen(false);
      }
    };
    pop.addEventListener("toggle", onToggle);
    return () => pop.removeEventListener("toggle", onToggle);
  }, []);

  // Re-position on scroll/resize while open so the menu stays anchored.
  useEffect(() => {
    if (!open) return;
    const sync = () => updatePosition();
    window.addEventListener("resize", sync);
    window.addEventListener("scroll", sync, true);
    return () => {
      window.removeEventListener("resize", sync);
      window.removeEventListener("scroll", sync, true);
    };
  }, [open, updatePosition]);

  // Keep the highlighted option scrolled into view inside tall lists (e.g. 31 days).
  useLayoutEffect(() => {
    if (!open || activeIndex < 0) return;
    optionRefs.current[activeIndex]?.scrollIntoView({ block: "nearest" });
  }, [open, activeIndex]);

  useEffect(() => () => window.clearTimeout(typeTimer.current), []);

  const pick = (index: number) => {
    const opt = options[index];
    if (!opt || opt.disabled) return;
    onChange(opt.value);
    closeMenu(true);
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (disabled) return;
    if (!open) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        openMenu(selectedIndex >= 0 ? selectedIndex : 0);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        openMenu(selectedIndex >= 0 ? selectedIndex : options.length - 1);
      } else if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        openMenu();
      }
      return;
    }

    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeMenu(true);
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setActiveIndex((cur) => nextOptionIndex(cur, 1, options.length));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActiveIndex((cur) => nextOptionIndex(cur, -1, options.length));
    } else if (e.key === "Home") {
      e.preventDefault();
      setActiveIndex(edgeOptionIndex("first", options.length));
    } else if (e.key === "End") {
      e.preventDefault();
      setActiveIndex(edgeOptionIndex("last", options.length));
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (activeIndex >= 0) pick(activeIndex);
    } else if (e.key === "Tab") {
      closeMenu(false);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) {
      window.clearTimeout(typeTimer.current);
      typeBuffer.current += e.key;
      const match = typeaheadOptionIndex(
        options.map((o) => o.label),
        typeBuffer.current,
        activeIndex,
      );
      if (match >= 0) setActiveIndex(match);
      typeTimer.current = window.setTimeout(() => {
        typeBuffer.current = "";
      }, 500);
    }
  };

  const selectedLabel = selectedIndex >= 0 ? options[selectedIndex]!.label : null;

  return (
    <>
      <button
        ref={triggerRef}
        id={id}
        type="button"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={listId}
        aria-label={ariaLabel}
        aria-activedescendant={open && activeIndex >= 0 ? `${listId}-${activeIndex}` : undefined}
        disabled={disabled}
        onClick={() => (open ? closeMenu(true) : openMenu())}
        onKeyDown={handleKeyDown}
        className={`flex items-center justify-between gap-2.5 text-left ${field} ${className}`}
      >
        <span className={selectedLabel ? "truncate text-fg" : "truncate text-muted"}>
          {selectedLabel ?? placeholder}
        </span>
        <ChevronDown
          className={`size-4 shrink-0 text-muted transition-transform ${open ? "rotate-180" : ""}`}
          aria-hidden
        />
      </button>
      <div
        ref={popoverRef}
        popover="auto"
        className="lh-popover"
        style={{
          position: "fixed",
          top: pos.top,
          left: pos.left,
          minWidth: pos.minWidth,
        }}
      >
        <div
          id={listId}
          role="listbox"
          tabIndex={-1}
          aria-label={ariaLabel}
          style={{ maxHeight: pos.maxHeight }}
          className="overflow-y-auto rounded-lg border border-edge bg-surface p-1 text-sm shadow-popover"
        >
          {options.map((opt, i) => {
            const isSelected = i === selectedIndex;
            const isActive = i === activeIndex;
            return (
              <div
                key={`${i}-${opt.label}`}
                id={`${listId}-${i}`}
                ref={(el) => {
                  optionRefs.current[i] = el;
                }}
                role="option"
                aria-selected={isSelected}
                aria-disabled={opt.disabled || undefined}
                data-active={isActive ? "true" : undefined}
                onPointerEnter={() => {
                  if (!opt.disabled) setActiveIndex(i);
                }}
                onMouseDown={(e) => {
                  // Keep focus on the trigger button so keyboard users stay anchored.
                  e.preventDefault();
                }}
                onClick={() => pick(i)}
                className={`flex cursor-pointer items-center justify-between gap-3 rounded-md px-2.5 py-1.5 select-none ${
                  opt.disabled ? "cursor-not-allowed opacity-45" : ""
                } ${
                  isActive
                    ? "bg-surface-2 text-fg"
                    : isSelected
                      ? "bg-accent/10 text-accent"
                      : "text-fg"
                }`}
              >
                <span className="truncate">{opt.label}</span>
                {isSelected && <Check className="size-3.5 shrink-0 text-accent" aria-hidden />}
              </div>
            );
          })}
        </div>
      </div>
    </>
  );
}
