import { useEffect, useRef, useState } from "react";
import { Check, CircleDashed, TriangleAlert } from "lucide-react";
import { api, errorText } from "../api";
import { setPrefs } from "../prefs";
import { useHelperState } from "../store";
import type { WifiStatus } from "../types";
import { AutostartRow } from "./AutostartRow";
import { RouterPanel } from "./RouterPanel";
import { SettingSelect, SettingSwitch } from "./SettingRow";

const STEPS = [
  { title: "Welcome to Lanhawk", body: Welcome },
  { title: "Your router", body: RouterStep },
  { title: "Wi-Fi details", body: WifiStep },
  { title: "Speed tests", body: SpeedStep },
  { title: "Notifications", body: NotifyStep },
] as const;

/** First-run guide. Every step can be skipped and found again in Settings. */
export function Onboarding() {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const [step, setStep] = useState(0);
  const { title, body: Body } = STEPS[step]!;
  const last = step === STEPS.length - 1;

  // A modal <dialog> keeps focus inside and makes the page behind it inert.
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  useEffect(() => heading.current?.focus(), [step]);

  const finish = () => setPrefs({ onboarded: true });

  return (
    <dialog
      ref={dialog}
      aria-labelledby="guide-title"
      // Escape skips the guide, like the button does.
      onCancel={(e) => {
        e.preventDefault();
        finish();
      }}
      className="m-auto w-[44rem] max-w-[calc(100vw-4rem)] rounded-card border border-line bg-surface p-0 text-fg shadow-2xl backdrop:bg-black/60"
    >
      <div className="flex min-h-[26rem] flex-col p-7">
        <p className="text-sm text-muted">
          Step {step + 1} of {STEPS.length}
        </p>
        <h2 id="guide-title" ref={heading} tabIndex={-1} className="mt-1 text-2xl font-semibold outline-none">
          {title}
        </h2>
        <div className="mt-4 flex-1">
          <Body />
        </div>
        <div className="mt-6 flex items-center justify-between text-sm">
          {!last && (
            <button type="button" onClick={finish} className="rounded-lg px-3 py-2 text-muted hover:text-fg">
              Skip setup
            </button>
          )}
          <div className="ml-auto flex gap-2">
            {step > 0 && (
              <button
                type="button"
                onClick={() => setStep(step - 1)}
                className="rounded-lg border border-line px-4 py-2 hover:bg-surface-2"
              >
                Back
              </button>
            )}
            <button
              type="button"
              onClick={() => (last ? finish() : setStep(step + 1))}
              className="rounded-lg bg-accent/10 px-4 py-2 font-medium text-accent hover:bg-accent/15"
            >
              {last ? "Finish" : "Next"}
            </button>
          </div>
        </div>
      </div>
    </dialog>
  );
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
      <div className="flex items-center gap-3 rounded-lg bg-surface-2 p-4" aria-live="polite">
        {helper.type === "connected" ? (
          <Check className="size-5 text-good" aria-hidden />
        ) : helper.type === "connecting" ? (
          <CircleDashed className="size-5 text-muted" aria-hidden />
        ) : (
          <TriangleAlert className="size-5 text-warn" aria-hidden />
        )}
        <span className="flex-1">
          {helper.type === "connected"
            ? "The background service is running. It keeps watching while this window is closed."
            : helper.type === "connecting"
              ? "Connecting to the background service…"
              : "The background service isn't running. Lanhawk needs it for history, usage and alerts."}
        </span>
        {helper.type === "fallback" && (
          <button
            type="button"
            onClick={() =>
              api.repairHelper().then(
                () => setError(null),
                (e: unknown) => setError(errorText(e)),
              )
            }
            className="rounded-lg border border-warn/50 px-3 py-1 text-sm font-medium text-warn hover:bg-warn/10"
          >
            Repair
          </button>
        )}
      </div>
      {error && <p className="text-sm text-bad">{error}</p>}
      <AutostartRow />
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

function WifiStep() {
  const [status, setStatus] = useState<WifiStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Checked again when the user comes back from Windows Settings.
  useEffect(() => {
    const check = () => {
      api.wifiSnapshot().then(setStatus, (e: unknown) => setError(errorText(e)));
    };
    check();
    window.addEventListener("focus", check);
    return () => window.removeEventListener("focus", check);
  }, []);

  const text = !status
    ? "Checking…"
    : status.type === "ready"
      ? "Lanhawk can read your Wi-Fi signal and channel."
      : status.type === "no_adapter"
        ? "This PC has no Wi-Fi adapter, so there is nothing to set up."
        : status.type === "radio_off"
          ? "Wi-Fi is turned off. Details appear when it is on."
          : status.type === "location_denied"
            ? "Windows hides Wi-Fi names from apps until you allow location access."
            : status.data;
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Windows treats nearby Wi-Fi names as location data. Lanhawk uses them only to show signal, channel
        and congestion; it never works out or stores where you are.
      </p>
      <p className="rounded-lg bg-surface-2 p-4" aria-live="polite">
        {text}
      </p>
      {status?.type === "location_denied" && (
        <button
          type="button"
          onClick={() => void api.openLocationSettings().catch((e: unknown) => setError(errorText(e)))}
          className="self-start rounded-lg border border-line px-4 py-2 text-sm hover:bg-surface-2"
        >
          Open location settings
        </button>
      )}
      {error && <p className="text-sm text-bad">{error}</p>}
    </div>
  );
}

function SpeedStep() {
  return (
    <div className="flex flex-col gap-4">
      <p className="text-muted">
        Speed tests use Cloudflare's servers, which see your IP address. A test sends and receives as much as
        your connection allows for a few seconds, so mind a data limit. Nothing runs until you start one or
        choose a schedule here.
      </p>
      <SettingSelect
        name="speedtest_every_hours"
        label="Automatic speed tests"
        options={[
          [null, "Off"],
          [6, "Every 6 hours"],
          [24, "Every day"],
        ]}
      />
    </div>
  );
}

function NotifyStep() {
  return (
    <div>
      <p className="text-muted">
        Mark the devices you know as trusted, and Lanhawk tells you about the rest.
      </p>
      <div className="mt-3 divide-y divide-line">
        <SettingSwitch name="notify_new_device" label="New devices" hint="Something joins for the first time." />
        <SettingSwitch
          name="notify_untrusted"
          label="Untrusted devices"
          hint="A device you haven't trusted comes back online."
        />
      </div>
    </div>
  );
}
