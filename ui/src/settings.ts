// Helper settings.

import { api } from "./api";
import { shared } from "./shared";
import type { Settings } from "./types";

const settings = shared<Settings>(api.getSettings);

export const useSettings = settings.useValue;

let last: Promise<unknown> = Promise.resolve();

/**
 * Saves a change through the helper; what it stored replaces the local value.
 * The helper takes all settings at once, so each change waits for the one
 * before it instead of undoing it.
 */
export function saveSettings(change: Partial<Settings>): Promise<void> {
  const save = last.then(async () => {
    const now = settings.get();
    if (now) settings.set(await api.setSettings({ ...now, ...change }));
  });
  last = save.catch(() => {});
  return save;
}
