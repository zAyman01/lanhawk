import { useEffect, useState } from "react";
import { Check, CircleDashed, Info, TriangleAlert, type LucideIcon } from "lucide-react";
import { api, errorText } from "../api";
import { useNetworks } from "../networks";
import { setPrefs } from "../prefs";
import { networkName } from "../scanState";
import { useHelperState } from "../store";
import type { HelperState, WifiStatus } from "../types";
import { reloadWifi, useWifi } from "../wifi";
import { AutostartRow } from "./AutostartRow";
import { Button } from "./Button";
import { DataPlanSettings } from "./DataPlanSettings";
import { Dialog } from "./Dialog";
import { fallbackText } from "./FallbackBanner";
import { NetworkAnswer } from "./NetworkBanner";
import { NotificationSettings } from "./NotificationSettings";
import { RepairButton } from "./RepairButton";
import { RouterPanel } from "./RouterPanel";
import { SpeedSchedule } from "./SpeedSchedule";

const STEPS = [
  { title: "Welcome to Lanhawk", body: Welcome },
  { title: "Your network", body: NetworkStep },
  { title: "Your router", body: RouterStep },
  { title: "Wi-Fi details", body: WifiStep },
  { title: "Data plan and speed tests", body: DataStep },
  { title: "Notifications", body: NotifyStep },
] as const;

/** First-run guide. Every step can be skipped and found again in Settings. */
export function Onboarding() {
  const [step, setStep] = useState(0);
  const { title, body: Body } = STEPS[step]!;
  const last = step === STEPS.length - 1;
  const finish = () => setPrefs({ onboarded: true });

  return (
    <Dialog title={title} onClose={finish} keepOpen className="w-[46rem]">
      <div className="-mx-6 mt-4 min-h-72 overflow-auto px-6">
        <Body />
      </div>
      <div className="mt-6 flex items-center gap-2">
        {!last && (
          <button type="button" onClick={finish} className="rounded-lg px-2 py-1.5 text-sm text-muted hover:text-fg">
            Skip setup
          </button>
        )}
        <p className="ml-auto pr-2 text-sm text-muted">
          Step {step + 1} of {STEPS.length}
        </p>
        {step > 0 && <Button onClick={() => setStep(step - 1)}>Back</Button>}
        <Button look="primary" onClick={() => (last ? finish() : setStep(step + 1))}>
          {last ? "Finish" : "Next"}
        </Button>
      </div>
    </Dialog>
  );
}

const TONE = {
  good: { icon: Check, tone: "text-good" },
  warn: { icon: TriangleAlert, tone: "text-warn" },
  info: { icon: Info, tone: "text-muted" },
  wait: { icon: CircleDashed, tone: "text-muted" },
} satisfies Record<string, { icon: LucideIcon; tone: string }>;
interface State {
  tone: keyof typeof TONE;
  text: string;
}

/** Whether a part of the setup works already. */
function Status({ tone, text, children }: State & { children?: React.ReactNode }) {
  const { icon: Icon, tone: color } = TONE[tone];
  return (
    <div className="flex items-center gap-3 rounded-lg bg-surface-2 p-4" aria-live="polite">
      <Icon className={`size-5 shrink-0 ${color}`} aria-hidden />
      <span className="flex-1">{text}</span>
      {children}
    </div>
  );
}

function serviceState(helper: HelperState): State {
  switch (helper.type) {
    case "connected":
      return {
        tone: "good",
        text: "The background service is running. It keeps watching while this window is closed.",
      };
    case "connecting":
      return { tone: "wait", text: "Connecting to the background service…" };
    case "fallback":
      return { tone: "warn", text: fallbackText(helper.data.reason) };
  }
}

function Welcome() {
  const helper = useHelperState();
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Lanhawk shows who is on your network, how fast it is, and what uses your data. Everything stays on
        this PC.
      </p>
      <Status {...serviceState(helper)}>
        {helper.type === "fallback" && <RepairButton onError={setError} />}
      </Status>
      {error && <p className="text-sm text-bad">{error}</p>}
      <AutostartRow />
    </div>
  );
}

const ANSWERED = {
  yes: { tone: "good", text: "Lanhawk scans this network." },
  no: { tone: "info", text: "Lanhawk leaves this network alone." },
  open: { tone: "wait", text: "Is this your network?" },
} satisfies Record<string, State>;

function NetworkStep() {
  const networks = useNetworks();
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        To find devices, Lanhawk asks every address on the network and looks at the router. Allow that only on a
        network that is yours or that you may check, not at work or in a hotel. Lanhawk asks once for each network.
      </p>
      {networks?.length ? (
        networks.map((n) => {
          const { tone, text } = ANSWERED[n.scan === null ? "open" : n.scan ? "yes" : "no"];
          return (
            <Status key={`${n.gateway.mac} ${n.gateway.ip}`} tone={tone} text={`${text} (${networkName(n)})`}>
              <NetworkAnswer network={n} onError={setError} />
            </Status>
          );
        })
      ) : (
        <Status tone="wait" text="Looking for your network. Lanhawk asks here or in a banner as soon as it finds one." />
      )}
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}
      <p className="text-sm text-muted">
        Pings, speed tests and data use per app work without this. You can change the answer in Settings.
      </p>
    </div>
  );
}

function RouterStep() {
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Some routers can tell Lanhawk more than a PC can see by itself. A login is optional.
      </p>
      <RouterPanel />
    </div>
  );
}

function wifiState(status: WifiStatus | null): State {
  switch (status?.type) {
    case undefined:
      return { tone: "wait", text: "Checking…" };
    case "ready":
      return { tone: "good", text: "Lanhawk can read your Wi-Fi signal and channel." };
    case "no_adapter":
      return { tone: "info", text: "This PC has no Wi-Fi adapter, so there is nothing to set up." };
    case "radio_off":
      return { tone: "info", text: "Wi-Fi is turned off. Details appear when it is on." };
    case "location_denied":
      return { tone: "warn", text: "Windows hides Wi-Fi names from apps until you allow location access." };
    case "error":
      return { tone: "warn", text: status!.data };
  }
}

function WifiStep() {
  const status = useWifi();
  const [error, setError] = useState<string | null>(null);

  // Checked again when the user comes back from Windows Settings.
  useEffect(() => {
    reloadWifi();
    window.addEventListener("focus", reloadWifi);
    return () => window.removeEventListener("focus", reloadWifi);
  }, []);

  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Windows treats nearby Wi-Fi names as location data. Lanhawk uses them only to show signal, channel,
        congestion and protection; it never works out or stores where you are.
      </p>
      <Status {...wifiState(status)} />
      {status?.type === "location_denied" && (
        <Button
          onClick={() => void api.openLocationSettings().catch((e: unknown) => setError(errorText(e)))}
          className="self-start"
        >
          Open location settings
        </Button>
      )}
      {error && <p className="text-sm text-bad">{error}</p>}
    </div>
  );
}

function DataStep() {
  return (
    <div>
      <p className="text-muted">
        If your internet plan has a monthly limit, Lanhawk counts what you use and warns you in time.
      </p>
      <div className="mt-2 divide-y divide-line">
        <DataPlanSettings />
        <SpeedSchedule />
      </div>
      <p className="mt-2 text-sm text-muted">
        Speed tests use Cloudflare's servers, which see your IP address. A test sends and receives as much as
        your connection allows for a few seconds. Nothing runs until you start one or choose a schedule.
      </p>
    </div>
  );
}

function NotifyStep() {
  return (
    <div>
      <p className="text-muted">
        Mark the devices you know as trusted, and Lanhawk tells you about the rest.
      </p>
      <div className="mt-2 divide-y divide-line">
        <NotificationSettings />
      </div>
    </div>
  );
}
