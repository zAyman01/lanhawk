import { useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Radar } from "lucide-react";
import { api, errorText } from "../api";
import { useNetworks } from "../networks";
import { networkName } from "../scanState";
import type { Network } from "../types";
import { Button } from "./Button";

/** Asks about each network this PC is on that has no answer yet. */
export function NetworkBanner() {
  const open = useNetworks()?.filter((n) => n.scan === null) ?? [];
  return (
    <AnimatePresence initial={false}>
      {open.map((n) => (
        <motion.div
          key={`${n.gateway.mac} ${n.gateway.ip}`}
          role="status"
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          className="shrink-0 overflow-hidden border-b border-accent/30 bg-accent/10"
        >
          <Question network={n} />
        </motion.div>
      ))}
    </AnimatePresence>
  );
}

function Question({ network }: { network: Network }) {
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2.5 text-sm sm:px-8">
      <Radar className="size-4 shrink-0 text-accent" aria-hidden />
      <div className="min-w-64 flex-1">
        <p>
          <span className="font-medium">Is this your network?</span>{" "}
          <span className="text-muted">{networkName(network)}</span>
        </p>
        <p>Lanhawk has not scanned it. Allow it only if it is yours or you may check it.</p>
        {error && (
          <p role="alert" className="text-bad">
            {error}
          </p>
        )}
      </div>
      <NetworkAnswer network={network} onError={setError} />
    </div>
  );
}

/** Buttons for the answers that are not chosen yet. */
export function NetworkAnswer({
  network,
  onError,
}: {
  network: Network;
  onError: (text: string | null) => void;
}) {
  const answer = (scan: boolean) =>
    void api.answerNetwork(network.gateway, scan).then(
      () => onError(null),
      (e: unknown) => onError(errorText(e)),
    );
  return (
    <div className="flex flex-wrap gap-2">
      {network.scan !== false && <Button onClick={() => answer(false)}>Leave it alone</Button>}
      {network.scan !== true && (
        <Button look="primary" onClick={() => answer(true)}>
          Scan this network
        </Button>
      )}
    </div>
  );
}
