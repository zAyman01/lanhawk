import { useEffect, useState } from "react";
import { Check, CircleDashed, Info, TriangleAlert, type LucideIcon } from "lucide-react";
import { api, errorText } from "../api";
import { useNetworks } from "../networks";
import { networkName } from "../scanState";
import { useHelperState } from "../store";
import type { WifiStatus } from "../types";
import { reloadWifi, useWifi } from "../wifi";
import { AccentPicker, ThemePicker } from "./AppearanceControls";
import { AutostartRow } from "./AutostartRow";
import { Button } from "./Button";
import { DataPlanSettings } from "./DataPlanSettings";
import { fallbackText } from "./FallbackBanner";
import { NetworkAnswer } from "./NetworkBanner";
import { NotificationSettings } from "./NotificationSettings";
import { OnboardingVisual, type StepId, type VisualTone } from "./OnboardingVisual";
import { cardSurface } from "./Page";
import { RepairButton } from "./RepairButton";
import { RouterPanel } from "./RouterPanel";
import { SettingRow } from "./SettingRow";
import { SpeedSchedule } from "./SpeedSchedule";

const STEPS: readonly { id: StepId; label: string; title: string; body: () => React.ReactNode }[] = [
  { id: "welcome", label: "Welcome", title: "Welcome to Lanhawk", body: Welcome },
  { id: "network", label: "Your network", title: "Your network", body: NetworkStep },
  { id: "router", label: "Your router", title: "Your router", body: RouterStep },
  { id: "wifi", label: "Wi-Fi", title: "Wi-Fi details", body: WifiStep },
  { id: "data", label: "Data & speed", title: "Data plan and speed tests", body: DataStep },
  { id: "notify", label: "Alerts", title: "Notifications", body: NotifyStep },
];

interface Props {
  /** True when re-opened from Settings (steps are clickable and Cancel doesn't reset first-run state). */
  reopened?: boolean;
  onDone: () => void;
}

function useVisualTone(step: StepId): VisualTone {
  const helper = useHelperState();
  const networks = useNetworks();
  const wifi = useWifi();
  if (step === "welcome") return helper.type === "fallback" ? "warn" : "neutral";
  if (step === "network") {
    if (networks?.some((n) => n.scan === true)) return "good";
    return "neutral";
  }
  if (step === "wifi") {
    if (wifi?.type === "ready") return "good";
    if (wifi?.type === "location_denied") return "warn";
  }
  return "neutral";
}

/** Full-window 6-step setup flow rendered directly below the 32px TitleBar. */
export function Onboarding({ reopened = false, onDone }: Props) {
  const [step, setStep] = useState(0);
  const current = STEPS[step]!;
  const Body = current.body;
  const last = step === STEPS.length - 1;
  const tone = useVisualTone(current.id);

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-bg md:flex-row">
      {/* Step progress rail */}
      <aside
        aria-label="Setup steps"
        className="flex shrink-0 flex-col border-b border-line bg-surface p-4 md:w-60 md:border-r md:border-b-0 md:p-6"
      >
        <p className="mb-3 text-xs font-semibold tracking-wider text-muted uppercase md:mb-5">
          {reopened ? "Setup guide" : "First-time setup"}
        </p>
        <ol className="flex gap-1.5 overflow-x-auto md:flex-1 md:flex-col md:overflow-visible">
          {STEPS.map((s, i) => {
            const active = i === step;
            const done = i < step;
            const canJump = reopened || i <= step;
            return (
              <li key={s.id} className="shrink-0">
                <button
                  type="button"
                  disabled={!canJump}
                  onClick={() => canJump && setStep(i)}
                  aria-current={active ? "step" : undefined}
                  className={`flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors disabled:opacity-50 ${
                    active
                      ? "bg-surface-2 font-medium text-fg"
                      : "text-muted hover:bg-surface-2/60 hover:text-fg"
                  }`}
                >
                  <span
                    className={`grid size-5 shrink-0 place-items-center rounded-full border text-[11px] font-semibold ${
                      active
                        ? "border-accent bg-accent text-bg"
                        : done
                          ? "border-good bg-good/15 text-good"
                          : "border-edge text-muted"
                    }`}
                    aria-hidden
                  >
                    {done ? <Check className="size-3" /> : i + 1}
                  </span>
                  <span className="whitespace-nowrap">{s.label}</span>
                </button>
              </li>
            );
          })}
        </ol>
        <button
          type="button"
          onClick={onDone}
          className="mt-3 hidden rounded-lg px-3 py-1.5 text-left text-sm text-muted hover:bg-surface-2 hover:text-fg md:block"
        >
          {reopened ? "Close guide" : "Skip setup"}
        </button>
      </aside>

      {/* Scrollable step content with pinned footer */}
      <div className="flex min-h-0 flex-1 flex-col">
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-6 sm:px-10 md:py-8">
          <div className="mx-auto flex w-full max-w-2xl flex-col">
            <OnboardingVisual step={current.id} tone={tone} />
            <h1 className="text-2xl font-semibold tracking-tight">{current.title}</h1>
            <div className="mt-4">
              <Body />
            </div>
          </div>
        </div>
        <footer className="flex shrink-0 items-center gap-3 border-t border-line bg-surface px-6 py-3.5 sm:px-10">
          <button
            type="button"
            onClick={onDone}
            className="rounded-lg px-2 py-1.5 text-sm text-muted hover:text-fg md:hidden"
          >
            {reopened ? "Close" : "Skip setup"}
          </button>
          <p className="text-sm text-muted">
            Step {step + 1} of {STEPS.length}
          </p>
          <div className="ml-auto flex items-center gap-2">
            {step > 0 && <Button onClick={() => setStep(step - 1)}>Back</Button>}
            {!last && step > 0 && (
              <Button onClick={() => setStep(step + 1)}>Skip for now</Button>
            )}
            <Button look="primary" onClick={() => (last ? onDone() : setStep(step + 1))}>
              {last ? "Finish" : "Next"}
            </Button>
          </div>
        </footer>
      </div>
    </div>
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

function Status({ tone, text, children }: State & { children?: React.ReactNode }) {
  const { icon: Icon, tone: color } = TONE[tone];
  return (
    <div className={`flex items-center gap-3 p-4 ${cardSurface}`} aria-live="polite">
      <Icon className={`size-5 shrink-0 ${color}`} aria-hidden />
      <span className="flex-1 text-sm">{text}</span>
      {children}
    </div>
  );
}

function Welcome() {
  const helper = useHelperState();
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="flex flex-col gap-5">
      <p className="max-w-prose text-muted">
        Lanhawk shows who is on your network, how fast it is, and what uses your data. Everything
        stays on this PC.
      </p>
      {helper.type === "fallback" && (
        <div className="flex flex-col gap-2">
          <Status tone="warn" text={fallbackText(helper.data.reason)}>
            <RepairButton onError={setError} />
          </Status>
          {error && (
            <p role="alert" className="text-sm text-bad">
              {error}
            </p>
          )}
        </div>
      )}
      <div className={`divide-y divide-line px-5 py-1 ${cardSurface}`}>
        <SettingRow label="Theme" hint="Applies immediately across the whole window.">
          <ThemePicker />
        </SettingRow>
        <SettingRow label="Accent color">
          <AccentPicker />
        </SettingRow>
        <AutostartRow />
      </div>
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
        To find devices, Lanhawk asks every address on the network and looks at the router. Allow
        that only on a network that is yours or that you may check, not at work or in a hotel.
        Lanhawk asks once for each network.
      </p>
      {networks?.length ? (
        networks.map((n) => {
          const { tone, text } = ANSWERED[n.scan === null ? "open" : n.scan ? "yes" : "no"];
          return (
            <Status
              key={`${n.gateway.mac} ${n.gateway.ip}`}
              tone={tone}
              text={`${text} (${networkName(n)})`}
            >
              <NetworkAnswer network={n} onError={setError} />
            </Status>
          );
        })
      ) : (
        <Status
          tone="wait"
          text="Looking for your network. Lanhawk asks here or in a banner as soon as it finds one."
        />
      )}
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}
      <p className="text-sm text-muted">
        Pings, speed tests and data use per app work without this. You can change the answer in
        Settings.
      </p>
    </div>
  );
}

function RouterStep() {
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Some routers can tell Lanhawk more than a PC can see by itself. A login is optional and can
        be added later in Settings.
      </p>
      <div className={`p-5 ${cardSurface}`}>
        <RouterPanel />
      </div>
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
        Windows treats nearby Wi-Fi names as location data. Lanhawk uses them only to show signal,
        channel, congestion and protection; it never works out or stores where you are.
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
      <p className="text-sm text-muted">
        Using Ethernet only? Skip this step — everything else works without it.
      </p>
    </div>
  );
}

function DataStep() {
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        If your internet plan has a monthly limit, Lanhawk counts what you use and warns you in
        time. Finishing this step does not start a speed test automatically.
      </p>
      <div className={`divide-y divide-line px-5 py-1 ${cardSurface}`}>
        <DataPlanSettings />
        <SpeedSchedule />
      </div>
      <p className="text-sm text-muted">
        Speed tests use Cloudflare's servers, which see your IP address. Scheduled tests count
        against any data plan limit above.
      </p>
    </div>
  );
}

function NotifyStep() {
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Mark the devices you know as trusted, and Lanhawk tells you about the rest.
      </p>
      <div className={`divide-y divide-line px-5 py-1 ${cardSurface}`}>
        <NotificationSettings />
      </div>
    </div>
  );
}
