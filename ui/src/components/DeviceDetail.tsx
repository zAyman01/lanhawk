import { useEffect, useId, useState } from "react";
import { motion } from "framer-motion";
import { GitMerge, Pin, Power, ShieldCheck, Trash2, X } from "lucide-react";
import { api, errorText } from "../api";
import { displayName } from "../devices";
import { ago, typeLabel } from "../format";
import { useRouter } from "../router";
import { removeDevice, upsertDevice } from "../store";
import type { Device, DeviceType } from "../types";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";
import { Badge, OnlineDot } from "./DeviceList";
import { Dialog } from "./Dialog";
import { MergeDialog } from "./MergeDialog";
import { cardSurface, field } from "./Page";
import { PresenceTimeline } from "./PresenceTimeline";
import { Select } from "./Select";
import { Tooltip } from "./Tooltip";
import { HistoryOf } from "./UsageDetail";

const LABEL_MAX = 64;

const TYPES = (Object.keys(typeLabel) as DeviceType[])
  .filter((t) => t !== "unknown")
  .sort((a, b) => typeLabel[a].localeCompare(typeLabel[b]));

export function DeviceDetail({
  device,
  devices,
  onClose,
  onMerged,
}: {
  device: Device;
  devices: Device[];
  onClose: () => void;
  onMerged: (into: number) => void;
}) {
  const nameId = useId();
  const typeId = useId();
  const [label, setLabel] = useState(device.label ?? "");
  const [error, setError] = useState<string | null>(null);
  const [asking, setAsking] = useState<"merge" | "forget" | null>(null);
  const [woken, setWoken] = useState(false);
  const traffic = useRouter()?.capabilities.client_traffic ?? false;
  const name = displayName(device);

  // Follow edits that arrive from elsewhere.
  useEffect(() => setLabel(device.label ?? ""), [device.label]);

  const run = async (op: () => Promise<void>) => {
    try {
      await op();
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };
  const change = (op: Promise<Device>) => void run(async () => upsertDevice(await op));

  const saveLabel = () => {
    const next = label.trim();
    if (next !== (device.label ?? "")) change(api.setLabel(device.id, next || null));
  };

  const merge = (into: Device) => {
    setAsking(null);
    void run(async () => {
      upsertDevice(await api.mergeDevices(device.id, into.id));
      removeDevice(device.id);
      onMerged(into.id);
    });
  };

  const forget = () => {
    setAsking(null);
    void run(async () => {
      await api.forgetDevice(device.id);
      onClose();
      removeDevice(device.id);
    });
  };

  const wake = () =>
    void run(async () => {
      setWoken(false);
      await api.wakeDevice(device.id);
      setWoken(true);
    });

  return (
    <motion.aside
      layoutId={`device-${device.id}`}
      aria-labelledby="detail-title"
      tabIndex={-1}
      className={`flex w-full flex-col gap-5 p-5 outline-none md:sticky md:top-6 md:max-h-[calc(100vh-8.5rem)] md:w-80 md:shrink-0 md:overflow-y-auto ${cardSurface}`}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      <header className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 id="detail-title" className="flex items-center gap-2 text-lg font-semibold">
            <OnlineDot online={device.online} />
            <Tooltip content={name} overflowOnly>
              <span className="truncate">{name}</span>
            </Tooltip>
          </h2>
          <p className="mt-1 text-sm text-muted">
            {device.online ? "Online now" : `Last seen ${ago(device.last_seen)}`}
          </p>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close details"
          className="rounded-lg p-1 text-muted hover:bg-surface-2 hover:text-fg"
        >
          <X className="size-4" aria-hidden />
        </button>
      </header>

      <div className="grid gap-3 text-sm">
        <div className="flex flex-col gap-1">
          <label htmlFor={nameId} className="text-muted">
            Name
          </label>
          <input
            id={nameId}
            value={label}
            maxLength={LABEL_MAX}
            placeholder={device.hostname ?? device.vendor ?? device.mac}
            onChange={(e) => setLabel(e.target.value)}
            onBlur={saveLabel}
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
            className={field}
          />
        </div>
        <div className="flex flex-col gap-1">
          <label htmlFor={typeId} className="text-muted">
            Type
          </label>
          <Select
            id={typeId}
            value={device.type_by_user ? device.device_type : ("" as const)}
            options={[
              {
                value: "" as const,
                label: device.type_by_user ? "Automatic" : `Automatic: ${typeLabel[device.device_type]}`,
              },
              ...TYPES.map((t) => ({ value: t, label: typeLabel[t] })),
            ]}
            onChange={(v) => change(api.setDeviceType(device.id, v || null))}
            className="w-full"
          />
        </div>
      </div>

      <div className="flex flex-wrap gap-2">
        <Toggle
          on={device.pinned}
          onClick={() => change(api.setPinned(device.id, !device.pinned))}
          icon={<Pin className="size-4" aria-hidden />}
          label={device.pinned ? "Pinned" : "Pin to top"}
        />
        <Toggle
          on={device.trusted}
          onClick={() => change(api.setTrusted(device.id, !device.trusted))}
          icon={<ShieldCheck className="size-4" aria-hidden />}
          label={device.trusted ? "Trusted" : "Trust"}
        />
        {/* A private address belongs to no network card, so nothing listens for it. */}
        {!device.online && !device.private_mac && (
          <Button onClick={wake}>
            <Power className="size-4" aria-hidden />
            Wake up
          </Button>
        )}
        <Button onClick={() => setAsking("merge")}>
          <GitMerge className="size-4" aria-hidden />
          Merge into…
        </Button>
        {!device.online && (
          <Button look="danger" onClick={() => setAsking("forget")}>
            <Trash2 className="size-4" aria-hidden />
            Forget
          </Button>
        )}
      </div>
      <p role="status" className="text-sm text-muted empty:hidden">
        {woken &&
          !device.online &&
          "Signal sent. The device starts only if it supports Wake-on-LAN and has it switched on."}
      </p>
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}

      <section aria-label="Presence" className="flex flex-col gap-2">
        <h3 className="text-sm font-medium">Last 7 days</h3>
        <PresenceTimeline deviceId={device.id} version={`${device.online}-${device.last_seen}`} />
      </section>

      {traffic && (
        <section aria-label="Data use" className="flex flex-col gap-2">
          <h3 className="text-sm font-medium">Data use, last 30 days</h3>
          <HistoryOf kind="device" id={device.id} name={name} range="month" height={130} />
        </section>
      )}

      <dl className="grid grid-cols-[auto_1fr] items-center gap-x-4 gap-y-1.5 text-sm">
        <Row k="IP" v={device.ip} copy="IP address" />
        <Row k="MAC" v={device.mac} copy="MAC address">
          {device.private_mac && <Badge tone="muted">Private</Badge>}
        </Row>
        <Row k="Maker" v={device.vendor} />
        <Row k="Hostname" v={device.hostname} />
        <Row k="First seen" v={new Date(device.first_seen).toLocaleString()} />
      </dl>

      {asking === "merge" && (
        <MergeDialog from={device} devices={devices} onPick={merge} onClose={() => setAsking(null)} />
      )}
      {asking === "forget" && (
        <Dialog title={`Forget ${name}?`} onClose={() => setAsking(null)}>
          <p className="mt-2 text-sm text-muted">
            Its name, history and data use are deleted for good. If it joins again, Lanhawk treats it as a new
            device.
          </p>
          <div className="mt-5 flex justify-end gap-2">
            <Button autoFocus onClick={() => setAsking(null)}>
              Cancel
            </Button>
            <Button look="danger" onClick={forget}>
              Forget device
            </Button>
          </div>
        </Dialog>
      )}
    </motion.aside>
  );
}

function Toggle({
  on,
  onClick,
  icon,
  label,
}: {
  on: boolean;
  onClick: () => void;
  icon: React.ReactNode;
  label: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`flex items-center gap-2 rounded-lg border px-3 py-1.5 text-sm ${
        on ? "border-accent/50 bg-accent/10 text-accent" : "border-line hover:bg-surface-2"
      }`}
    >
      {icon}
      {label}
    </button>
  );
}

function Row({
  k,
  v,
  copy,
  children,
}: {
  k: string;
  v: string | null;
  /** What the copy button copies; no button without it. */
  copy?: string;
  children?: React.ReactNode;
}) {
  return (
    <>
      <dt className="text-muted">{k}</dt>
      <dd className="flex min-h-6 min-w-0 items-center gap-1.5">
        <Tooltip content={v} overflowOnly>
          <span className="truncate select-text">{v ?? "—"}</span>
        </Tooltip>
        {copy && v && <CopyButton text={v} what={copy} />}
        {children}
      </dd>
    </>
  );
}
