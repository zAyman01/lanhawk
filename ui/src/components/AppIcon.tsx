import { useEffect, useState } from "react";
import { AppWindow } from "lucide-react";
import { api } from "../api";

/** The exe's own icon, or a generic one. Decorative: the name sits beside it. */
export function AppIcon({ path, size = 24 }: { path: string | null; size?: number }) {
  const [src, setSrc] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setSrc(null);
    if (path) void api.appIcon(path).then((url) => live && setSrc(url));
    return () => {
      live = false;
    };
  }, [path]);

  return src ? (
    <img src={src} width={size} height={size} alt="" className="shrink-0" draggable={false} />
  ) : (
    <AppWindow size={size} aria-hidden className="shrink-0 text-muted" />
  );
}
