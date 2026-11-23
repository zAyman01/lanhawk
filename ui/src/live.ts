// Live mode: 1 s probes and Wi-Fi reads while a live page is on screen.

import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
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
    // Closing to the tray turns live mode off in the backend; the window
    // coming back turns it on again even if no visibilitychange fires.
    const unlisten = listen("lanhawk://shown", update);
    return () => {
      document.removeEventListener("visibilitychange", update);
      void unlisten.then((f) => f());
      send(false);
    };
  }, []);
}
