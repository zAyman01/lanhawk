import { useState } from "react";
import { LayoutGroup } from "framer-motion";
import { useDevices } from "../store";
import { DeviceList } from "../components/DeviceList";
import { DeviceDetail } from "../components/DeviceDetail";

export function Devices() {
  const devices = useDevices();
  const [selected, setSelected] = useState<number | null>(null);
  const device = devices.find((d) => d.id === selected) ?? null;
  const online = devices.filter((d) => d.online).length;

  return (
    <section aria-labelledby="page-title">
      <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
        Devices
      </h1>
      <p className="mt-1 text-muted">
        {devices.length === 0
          ? "Everything on your network."
          : `${online} online, ${devices.length} known.`}
      </p>
      <LayoutGroup>
        <div className="mt-6 flex items-start gap-6">
          <div className="min-w-0 flex-1">
            <DeviceList devices={devices} selectedId={selected} onOpen={setSelected} />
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
