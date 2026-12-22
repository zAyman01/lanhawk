import { useEffect, useState } from "react";
import { motion } from "framer-motion";
import { GitMerge, Pin, ShieldCheck, X } from "lucide-react";
import { api, errorText } from "../api";
import { displayName, removeDevice, upsertDevice } from "../store";
import { ago, typeLabel } from "../format";
import type { Device } from "../types";
import { Badge, OnlineDot } from "./DeviceList";
import { MergeDialog } from "./MergeDialog";
import { PresenceTimeline } from "./PresenceTimeline";
import { HistoryOf } from "./UsageDetail";
import { useRouter } from "../router";

const LABEL_MAX = 64;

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
  const [label, setLabel] = useState(device.label ?? "");
  const [error, setError] = useState<string | null>(null);
  const [merging, setMerging] = useState(false);
  const traffic = useRouter()?.capabilities.client_traffic ?? false;

  // Follow edits that arrive from elsewhere (events), and device switches.
  useEffect(() => setLabel(device.label ?? ""), [device.id, device.label]);
  useEffect(() => setError(null), [device.id]);

  const run = async (op: Promise<Device>) => {
    try {
      upsertDevice(await op);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const saveLabel = () => {
    const next = label.trim();
    if (next === (device.label ?? "")) return;
    void run(api.setLabel(device.id, next === "" ? null : next));
  };

  const merge = async (into: Device) => {
    setMerging(false);
    try {
      upsertDevice(await api.mergeDevices(device.id, into.id));
      removeDevice(device.id);
      onMerged(into.id);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <motion.aside
      layoutId={`device-${device.id}`}
      aria-labelledby="detail-title"
      className="flex w-80 shrink-0 flex-col gap-5 rounded-card border border-line bg-surface p-5"
      onKeyDown={(e) => e.key === "Escape" && !merging && onClose()}
    >
      <header className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 id="detail-title" className="flex items-center gap-2 text-lg font-semibold">
            <OnlineDot online={device.online} />
            <span className="truncate">{displayName(device)}</span>
          </h2>
          <p className="mt-1 text-sm text-muted">
            {device.online ? "Online now" : `Last seen ${ago(device.last_seen)}`}
          </p>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close details"
          className="rounded-lg p-1 text-muted hover:text-fg"
        >
          <X className="size-4" />
        </button>
      </header>

      <label className="flex flex-col gap-1 text-sm">
        <span className="text-muted">Name</span>
        <input
          value={label}
          maxLength={LABEL_MAX}
          placeholder={device.hostname ?? device.vendor ?? device.mac}
          onChange={(e) => setLabel(e.target.value)}
          onBlur={saveLabel}
          onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
          className="rounded-lg border border-line bg-surface-2 px-3 py-2 outline-none focus:border-accent"
        />
      </label>

      <div className="flex flex-wrap gap-2">
        <Toggle
          on={device.pinned}
          onClick={() => void run(api.setPinned(device.id, !device.pinned))}
          icon={<Pin className="size-4" />}
          label={device.pinned ? "Pinned" : "Pin to top"}
        />
        <Toggle
          on={device.trusted}
          onClick={() => void run(api.setTrusted(device.id, !device.trusted))}
          icon={<ShieldCheck className="size-4" />}
          label={device.trusted ? "Trusted" : "Trust"}
        />
        <button
          type="button"
          onClick={() => setMerging(true)}
          className="flex items-center gap-2 rounded-lg border border-line px-3 py-1.5 text-sm hover:bg-surface-2"
        >
          <GitMerge className="size-4" /> Merge into…
        </button>
      </div>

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
          <h3 className="text-sm font-medium">Data use, last 7 days</h3>
          <HistoryOf kind="device" id={device.id} name={displayName(device)} range="week" height={120} />
        </section>
      )}

      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-sm">
        <Row k="IP" v={device.ip ?? "—"} />
        <Row k="MAC" v={device.mac} mono>
          {device.private_mac && <Badge tone="muted">Private</Badge>}
        </Row>
        <Row k="Vendor" v={device.vendor ?? "—"} />
        <Row k="Hostname" v={device.hostname ?? "—"} />
        <Row k="Type" v={typeLabel[device.device_type] ?? device.device_type} />
        <Row k="First seen" v={new Date(device.first_seen).toLocaleString()} />
      </dl>

      {merging && (
        <MergeDialog
          from={device}
          devices={devices}
          onPick={(d) => void merge(d)}
          onClose={() => setMerging(false)}
        />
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
  mono,
  children,
}: {
  k: string;
  v: string;
  mono?: boolean;
  children?: React.ReactNode;
}) {
  return (
    <>
      <dt className="text-muted">{k}</dt>
      <dd className={`flex items-center gap-2 truncate ${mono ? "font-mono text-xs" : ""}`}>
        {v}
        {children}
      </dd>
    </>
  );
}
