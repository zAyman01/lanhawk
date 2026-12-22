import { useState } from "react";
import { LayoutGroup } from "framer-motion";
import { useDevices } from "../store";
import { DeviceDetail } from "../components/DeviceDetail";
import { DeviceList } from "../components/DeviceList";
import { NetworkMap } from "../components/NetworkMap";
import { Segmented } from "../components/Segmented";

const VIEWS = [
  { id: "map", label: "Map" },
  { id: "list", label: "List" },
] as const;

export function Devices() {
  const devices = useDevices();
  const [view, setView] = useState<"map" | "list">("map");
  const [selected, setSelected] = useState<number | null>(null);
  const device = devices.find((d) => d.id === selected) ?? null;
  const online = devices.filter((d) => d.online).length;

  return (
    <section aria-labelledby="page-title">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
            Devices
          </h1>
          <p className="mt-1 text-muted">
            {devices.length === 0
              ? "Everything on your network."
              : `${online} online, ${devices.length} known.`}
          </p>
        </div>
        <Segmented label="View" options={VIEWS} value={view} onChange={setView} />
      </div>
      <LayoutGroup>
        <div className="mt-6 flex items-start gap-6">
          <div className="min-w-0 flex-1">
            {view === "map" ? (
              <NetworkMap devices={devices} selectedId={selected} onOpen={setSelected} />
            ) : (
              <DeviceList devices={devices} selectedId={selected} onOpen={setSelected} />
            )}
          </div>
          {device && (
            <DeviceDetail
              key={device.id}
              device={device}
              devices={devices}
              onClose={() => setSelected(null)}
              onMerged={setSelected}
            />
          )}
        </div>
      </LayoutGroup>
    </section>
  );
}
