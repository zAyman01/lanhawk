// Live mode: 1 s probes and Wi-Fi reads while a live page is on screen.

import { useEffect } from "react";
import { api } from "./api";

function send(on: boolean) {
  api.setLive(on).catch((e: unknown) => console.error("set_live failed", e));
}

/** Keeps live mode on while the calling page is mounted and visible. */
export function useLiveMode() {
  useEffect(() => {
    const update = () => send(document.visibilityState === "visible");
    update();
    document.addEventListener("visibilitychange", update);
    return () => {
      document.removeEventListener("visibilitychange", update);
      send(false);
    };
  }, []);
}
