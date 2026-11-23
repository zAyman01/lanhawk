import { useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { TriangleAlert } from "lucide-react";
import { api, errorText } from "../api";
import { useHelperState } from "../store";

export function FallbackBanner() {
  const helper = useHelperState();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const repair = async () => {
    setBusy(true);
    try {
      await api.repairHelper();
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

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
              {helper.data.reason.type === "access_denied"
                ? "Background service is set up for another Windows user. Showing a live view only; Repair to use it from this account."
                : "Background service isn't running. Showing a live view only; history and changes are paused."}
              {error && <span className="ml-2 text-bad">{error}</span>}
            </span>
            <button
              type="button"
              disabled={busy}
              onClick={() => void repair()}
              className="rounded-lg border border-warn/50 px-3 py-1 font-medium text-warn hover:bg-warn/10 disabled:opacity-50"
            >
              Repair
            </button>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
