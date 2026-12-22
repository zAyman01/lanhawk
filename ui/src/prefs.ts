// Look and first-run state of this window, kept in localStorage. Everything
// the helper needs is in `Settings` instead.

import { useSyncExternalStore } from "react";

export const THEMES = ["dark", "light"] as const;
export const ACCENTS = ["sky", "violet", "emerald", "amber", "rose"] as const;

export type Theme = (typeof THEMES)[number];
export type Accent = (typeof ACCENTS)[number];

export interface Prefs {
  theme: Theme;
  accent: Accent;
  /** No blur, glow or map animation, and minimal motion. */
  lowEffects: boolean;
  onboarded: boolean;
}

export const DEFAULT_PREFS: Prefs = {
  theme: "dark",
  accent: "sky",
  lowEffects: false,
  onboarded: false,
};

const KEY = "lanhawk.prefs";

/** Stored text to preferences; anything missing or unknown is the default. */
export function parsePrefs(raw: string | null): Prefs {
  let v: Partial<Record<keyof Prefs, unknown>> = {};
  try {
    const parsed: unknown = JSON.parse(raw ?? "{}");
    if (parsed && typeof parsed === "object") v = parsed;
  } catch {
    // Unreadable: defaults.
  }
  return {
    theme: THEMES.find((t) => t === v.theme) ?? DEFAULT_PREFS.theme,
    accent: ACCENTS.find((a) => a === v.accent) ?? DEFAULT_PREFS.accent,
    lowEffects: v.lowEffects === true,
    onboarded: v.onboarded === true,
  };
}

let prefs = DEFAULT_PREFS;
const listeners = new Set<() => void>();

function apply() {
  const root = document.documentElement;
  root.dataset.theme = prefs.theme;
  root.dataset.accent = prefs.accent;
  root.dataset.effects = prefs.lowEffects ? "low" : "full";
}

/** Called once before the first render, so the theme never flashes. */
export function loadPrefs() {
  prefs = parsePrefs(localStorage.getItem(KEY));
  apply();
}

export function setPrefs(change: Partial<Prefs>) {
  prefs = { ...prefs, ...change };
  localStorage.setItem(KEY, JSON.stringify(prefs));
  apply();
  for (const l of listeners) l();
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function usePrefs(): Prefs {
  return useSyncExternalStore(subscribe, () => prefs);
}
