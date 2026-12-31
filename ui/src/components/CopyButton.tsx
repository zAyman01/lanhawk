import { useEffect, useState } from "react";
import { Check, Copy } from "lucide-react";
import { Tooltip } from "./Tooltip";

/** Copies `text`. `what` completes "Copy …" for screen readers and the tooltip. */
export function CopyButton({ text, what }: { text: string; what: string }) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");

  useEffect(() => {
    if (state === "idle") return;
    const timer = window.setTimeout(() => setState("idle"), 2_000);
    return () => window.clearTimeout(timer);
  }, [state]);

  const copy = () =>
    navigator.clipboard.writeText(text).then(
      () => setState("copied"),
      () => setState("failed"),
    );
  const Icon = state === "copied" ? Check : Copy;
  const tip =
    state === "failed" ? "Could not copy. Select the text and press Ctrl+C." : `Copy ${what}`;
  return (
    <>
      <Tooltip content={tip}>
        <button
          type="button"
          onClick={() => void copy()}
          aria-label={`Copy ${what}`}
          className="grid size-6 shrink-0 place-items-center rounded-md text-muted hover:bg-surface-2 hover:text-fg"
        >
          <Icon className={`size-3.5 ${state === "copied" ? "text-good" : ""}`} aria-hidden />
        </button>
      </Tooltip>
      <span role="status" className="sr-only">
        {state === "copied" ? "Copied" : state === "failed" ? "Could not copy" : ""}
      </span>
    </>
  );
}
