import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { loadPrefs } from "./prefs";
import "./styles.css";

loadPrefs();

// Suppress default WebView2 browser menu in release builds, while preserving
// right-click Copy/Paste inside editable fields and on selectable text.
if (import.meta.env.PROD) {
  document.addEventListener("contextmenu", (e) => {
    const target = e.target instanceof Element ? e.target : null;
    if (target?.closest("input, textarea, [contenteditable='true'], .select-text")) {
      return;
    }
    const sel = window.getSelection();
    if (sel && sel.toString().trim().length > 0) {
      return;
    }
    e.preventDefault();
  });
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
