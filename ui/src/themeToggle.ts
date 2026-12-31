// Pure theme-cycle logic for the titlebar quick toggle.

export type ThemeChoice = "dark" | "light" | "system";

const ORDER: readonly ThemeChoice[] = ["dark", "light", "system"];

const LABEL: Record<ThemeChoice, string> = {
  dark: "Dark",
  light: "Light",
  system: "Same as Windows",
};

/** Cycles dark -> light -> system -> dark. */
export function nextTheme(current: ThemeChoice): ThemeChoice {
  const idx = ORDER.indexOf(current);
  return ORDER[(idx + 1) % ORDER.length]!;
}

/** Explains the current theme mode and what clicking will switch to. */
export function themeTooltip(current: ThemeChoice, contrastTheme: boolean): string {
  if (contrastTheme) {
    return "Windows contrast theme controls colors";
  }
  const next = nextTheme(current);
  return `Theme: ${LABEL[current]} (click for ${LABEL[next]})`;
}
