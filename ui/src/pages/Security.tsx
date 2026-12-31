import { useState } from "react";
import { CircleCheck, CircleQuestionMark, Lightbulb, ShieldAlert, TriangleAlert, type LucideIcon } from "lucide-react";
import { api, errorText } from "../api";
import { Button } from "../components/Button";
import { card, Page } from "../components/Page";
import { OpenRouterPage } from "../components/RouterPanel";
import { SecurityShield } from "../components/SecurityShield";
import { Tooltip } from "../components/Tooltip";
import { deviceAt, displayName } from "../devices";
import type { PageProps } from "../pages";
import { useRouter } from "../router";
import { portText, verdict, type Check, type Level } from "../security";
import { useSecurityChecks } from "../securityChecks";
import { useDevices } from "../store";
import type { Device, PortForward } from "../types";
import { useWifi } from "../wifi";

const LEVEL: Record<Level, { label: string; icon: LucideIcon; tone: string }> = {
  bad: { label: "Fix this", icon: ShieldAlert, tone: "text-bad" },
  warn: { label: "Look at this", icon: TriangleAlert, tone: "text-warn" },
  tip: { label: "Tip", icon: Lightbulb, tone: "text-accent" },
  unknown: { label: "Not checked", icon: CircleQuestionMark, tone: "text-muted" },
  ok: { label: "Good", icon: CircleCheck, tone: "text-good" },
};

export function Security({ go }: PageProps) {
  const checks = useSecurityChecks();
  const router = useRouter();
  const wifi = useWifi();
  const devices = useDevices();
  const [error, setError] = useState<string | null>(null);

  const action = (c: Check) => {
    if (c.id === "wifi" && wifi?.type === "location_denied") {
      return (
        <Button
          onClick={() =>
            api.openLocationSettings().then(
              () => setError(null),
              (e: unknown) => setError(errorText(e)),
            )
          }
        >
          Open location settings
        </Button>
      );
    }
    if (c.id === "devices" && c.level === "warn") {
      return <Button onClick={() => go("devices", "untrusted")}>Show devices</Button>;
    }
    if (c.id === "ports" && c.level === "unknown") {
      return <Button onClick={() => go("settings", "router")}>Router settings</Button>;
    }
    return null;
  };

  return (
    <Page
      title="Security"
      text="How safely your network is set up, from what Lanhawk can see. It changes nothing by itself."
      controls={router?.admin_page && <OpenRouterPage onError={setError} />}
    >
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}
      <div className={`${card} flex items-center gap-5`} aria-live="polite">
        <SecurityShield checks={checks} className="size-10" />
        <p className="text-lg font-semibold">{verdict(checks)}</p>
      </div>
      <ul className={`${card} divide-y divide-line py-1`}>
        {checks.map((c) => {
          const { label, icon: Icon, tone } = LEVEL[c.level];
          return (
            <li key={c.id} className="flex items-start gap-4 py-4">
              <Icon className={`mt-0.5 size-5 shrink-0 ${tone}`} aria-hidden />
              <div className="min-w-0 flex-1">
                <h2 className="font-medium">{c.title}</h2>
                <p className="mt-1 max-w-prose text-sm text-muted">{c.text}</p>
              </div>
              <div className="flex shrink-0 flex-col items-end gap-2">
                <span className={`text-sm font-medium ${tone}`}>{label}</span>
                {action(c)}
              </div>
            </li>
          );
        })}
      </ul>
      {!!router?.port_forwards?.length && <Ports ports={router.port_forwards} devices={devices} />}
    </Page>
  );
}

function Ports({ ports, devices }: { ports: readonly PortForward[]; devices: readonly Device[] }) {
  const nameOf = (ip: string | null) => {
    const d = deviceAt(devices, ip);
    return d ? displayName(d) : "—";
  };
  return (
    <section aria-labelledby="ports-title" className={card}>
      <h2 id="ports-title" className="mb-3 font-medium">
        Ports the router passes on
      </h2>
      <div className="overflow-x-auto">
        <table className="w-full text-sm">
          <thead className="text-left text-muted">
            <tr>
              <th className="py-1.5 pr-4 font-normal">From the internet</th>
              <th className="py-1.5 pr-4 font-normal">To device</th>
              <th className="py-1.5 pr-4 font-normal">Address</th>
              <th className="py-1.5 pr-4 font-normal">Name of the rule</th>
              <th className="py-1.5 font-normal">State</th>
            </tr>
          </thead>
          <tbody>
            {ports.map((p, i) => (
              <tr key={i} className="border-t border-line">
                <td className="py-2 pr-4 tabular-nums">{portText(p)}</td>
                <td className="py-2 pr-4">{nameOf(p.internal_ip)}</td>
                <td className="py-2 pr-4 tabular-nums select-text">
                  {p.internal_ip ? `${p.internal_ip}:${p.internal_port}` : `Port ${p.internal_port}`}
                </td>
                <td className="max-w-56 py-2 pr-4">
                  <Tooltip content={p.description} overflowOnly>
                    <span className="block truncate">{p.description || "—"}</span>
                  </Tooltip>
                </td>
                <td className="py-2">{p.enabled ? "Open" : "Off"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
