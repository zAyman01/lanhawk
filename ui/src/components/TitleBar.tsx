import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Monitor, Moon, Square, Sun, X } from "lucide-react";
import logo from "../../../crates/lanhawk-app/icons/icon.svg";
import { setPrefs, usePrefs } from "../prefs";
import { nextTheme, themeTooltip } from "../themeToggle";
import { Tooltip } from "./Tooltip";

const THEME_ICON = {
  dark: Moon,
  light: Sun,
  system: Monitor,
} as const;

/** Custom 32px frameless titlebar with drag region, theme toggle, and window controls. */
export function TitleBar() {
  const { theme } = usePrefs();
  const [maximized, setMaximized] = useState(false);
  const [contrast, setContrast] = useState(() => matchMedia("(forced-colors: active)").matches);
  const appWindow = getCurrentWindow();

  useEffect(() => {
    let active = true;
    const sync = () => {
      void appWindow.isMaximized().then((m) => {
        if (active) setMaximized(m);
      });
    };
    sync();
    const unlisten = appWindow.onResized(sync);
    return () => {
      active = false;
      void unlisten.then((fn) => fn());
    };
  }, [appWindow]);

  useEffect(() => {
    const media = matchMedia("(forced-colors: active)");
    const onChange = () => setContrast(media.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  const ThemeIcon = THEME_ICON[theme];
  const tip = themeTooltip(theme, contrast);
  const btn =
    "grid h-8 w-11 place-items-center text-muted transition-colors hover:bg-surface-2 hover:text-fg focus-visible:outline-offset-[-2px]";

  return (
    <div className="flex h-8 shrink-0 items-center border-b border-line bg-surface select-none">
      <div
        data-tauri-drag-region
        className="flex h-full min-w-0 flex-1 items-center gap-2 pl-3"
      >
        <img src={logo} alt="" className="pointer-events-none size-4 shrink-0" draggable={false} />
        <span className="pointer-events-none truncate text-xs font-semibold tracking-tight text-fg">
          Lanhawk
        </span>
      </div>
      <div className="flex h-full shrink-0 items-center">
        <Tooltip content={tip} side="bottom">
          <button
            type="button"
            data-titlebar-btn
            disabled={contrast}
            aria-label={tip}
            onClick={() => setPrefs({ theme: nextTheme(theme) })}
            className="grid h-8 w-9 place-items-center text-muted transition-colors hover:bg-surface-2 hover:text-fg disabled:opacity-50 focus-visible:outline-offset-[-2px]"
          >
            <ThemeIcon className="size-3.5" aria-hidden />
          </button>
        </Tooltip>
        <span className="mx-1 h-3.5 w-px bg-line" aria-hidden />
        <button
          type="button"
          data-titlebar-btn
          aria-label="Minimize"
          onClick={() => void appWindow.minimize()}
          className={btn}
        >
          <Minus className="size-3.5" aria-hidden />
        </button>
        <button
          type="button"
          data-titlebar-btn
          aria-label={maximized ? "Restore" : "Maximize"}
          onClick={() => void appWindow.toggleMaximize()}
          className={btn}
        >
          {maximized ? (
            <Copy className="size-3 -scale-x-100" aria-hidden />
          ) : (
            <Square className="size-3" aria-hidden />
          )}
        </button>
        <button
          type="button"
          data-titlebar-btn
          aria-label="Close to tray"
          onClick={() => void appWindow.close()}
          className="grid h-8 w-11 place-items-center text-muted transition-colors hover:bg-bad hover:text-white focus-visible:outline-offset-[-2px]"
        >
          <X className="size-4" aria-hidden />
        </button>
      </div>
    </div>
  );
}
