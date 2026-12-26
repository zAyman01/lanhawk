import { useId, useState } from "react";
import { api, errorText } from "../api";
import { useNetworks } from "../networks";
import { networkName } from "../scanState";
import { useHelperState } from "../store";
import type { Network } from "../types";
import { SettingRow, Switch } from "./SettingRow";

/** The answer for each network this PC is on, to change it later. */
export function NetworkSettings() {
  const networks = useNetworks();
  if (!networks?.length) {
    return (
      <SettingRow label="Scan this network" hint="Lanhawk does not recognize a network yet. Nothing is scanned.">
        {null}
      </SettingRow>
    );
  }
  return networks.map((n) => <NetworkSwitch key={`${n.gateway.mac} ${n.gateway.ip}`} network={n} />);
}

function NetworkSwitch({ network }: { network: Network }) {
  const id = useId();
  const kept = useHelperState().type !== "fallback";
  const [error, setError] = useState<string | null>(null);
  return (
    <SettingRow
      id={id}
      label="Scan this network"
      hint={`${networkName(network)}. Allow it only if it is yours or you may check it.${
        kept ? "" : " Without the background service this lasts until Lanhawk closes."
      }`}
      error={error}
    >
      <Switch
        id={id}
        on={network.scan === true}
        onChange={(scan) =>
          void api.answerNetwork(network.gateway, scan).then(
            () => setError(null),
            (e: unknown) => setError(errorText(e)),
          )
        }
      />
    </SettingRow>
  );
}
