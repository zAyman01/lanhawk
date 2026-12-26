import { useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { TriangleAlert } from "lucide-react";
import { useHelperState } from "../store";
import type { FallbackReason } from "../types";
import { RepairButton } from "./RepairButton";

/** Why the window works without the background service. */
export function fallbackText(reason: FallbackReason): string {
  switch (reason.type) {
    case "access_denied":
      return "The background service is set up for another Windows user, so you see a live view only. Repair lets this account use it.";
    case "version_mismatch":
      return "The background service has another version than this window, so you see a live view only. Repair it, or install Lanhawk again.";
    case "not_running":
      return "The background service isn't running, so you see a live view only: no history and no changes.";
    case "error":
      return "This window can't reach the background service, so you see a live view only: no history and no changes.";
  }
}

export function FallbackBanner() {
  const helper = useHelperState();
  const [error, setError] = useState<string | null>(null);

  return (
    <AnimatePresence initial={false}>
      {helper.type === "fallback" && (
        <motion.div
          role="status"
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          className="overflow-hidden border-b border-warn/30 bg-warn/10"
        >
          <div className="flex items-center gap-3 px-8 py-2.5 text-sm">
            <TriangleAlert className="size-4 shrink-0 text-warn" aria-hidden />
            <span className="flex-1">
              {fallbackText(helper.data.reason)}
              {error && <span className="ml-2 text-bad">{error}</span>}
            </span>
            <RepairButton onError={setError} />
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
