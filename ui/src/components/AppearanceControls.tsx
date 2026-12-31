import { useId } from "react";
import { ACCENTS, setPrefs, usePrefs, type Accent } from "../prefs";
import { Segmented } from "./Segmented";
import { Tooltip } from "./Tooltip";

export const THEME_OPTIONS = [
  { id: "system", label: "Same as Windows" },
  { id: "dark", label: "Dark" },
  { id: "light", label: "Light" },
] as const;

const ACCENT_LABEL: Record<Accent, string> = {
  sky: "Sky",
  violet: "Violet",
  emerald: "Emerald",
  amber: "Amber",
  rose: "Rose",
};

export function ThemePicker() {
  const prefs = usePrefs();
  return (
    <Segmented
      label="Theme"
      options={THEME_OPTIONS}
      value={prefs.theme}
      onChange={(theme) => setPrefs({ theme })}
    />
  );
}

export function AccentPicker() {
  const { accent } = usePrefs();
  const name = useId();
  return (
    <fieldset className="flex gap-1.5">
      <legend className="sr-only">Accent color</legend>
      {ACCENTS.map((a) => (
        <Tooltip key={a} content={ACCENT_LABEL[a]}>
          <label className="grid size-8 cursor-pointer place-items-center rounded-full border-2 border-transparent forced-color-adjust-none has-checked:border-fg has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-accent">
            <input
              type="radio"
              name={name}
              value={a}
              checked={accent === a}
              onChange={() => setPrefs({ accent: a })}
              className="sr-only"
              aria-label={ACCENT_LABEL[a]}
            />
            <span className="size-5 rounded-full" style={{ background: `var(--accent-${a})` }} aria-hidden />
          </label>
        </Tooltip>
      ))}
    </fieldset>
  );
}
