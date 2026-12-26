import { useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { LayoutGroup } from "framer-motion";
import { Search, ShieldCheck } from "lucide-react";
import { Button } from "../components/Button";
import { DeviceDetail } from "../components/DeviceDetail";
import { DeviceList } from "../components/DeviceList";
import { ExportButton } from "../components/ExportButton";
import { NetworkMap } from "../components/NetworkMap";
import { Notice } from "../components/Notice";
import { field, Page } from "../components/Page";
import { Segmented } from "../components/Segmented";
import { TrustDialog } from "../components/TrustDialog";
import { localStamp } from "../csv";
import { DEVICE_FILTERS, displayName, matches, passes, type DeviceFilter } from "../devices";
import { typeLabel } from "../format";
import { useScanState } from "../networks";
import type { PageProps } from "../pages";
import { notScanned } from "../scanState";
import { useDevices } from "../store";

const VIEWS = [
  { id: "map", label: "Map" },
  { id: "list", label: "List" },
] as const;

export function Devices({ go, view: start }: PageProps) {
  const blocked = notScanned(useScanState());
  const devices = useDevices();
  const asked = DEVICE_FILTERS.find((f) => f.id === start)?.id;
  // A filter asked for by another page may match offline devices: the list has both.
  const [view, setView] = useState<"map" | "list">(asked ? "list" : "map");
  const [filter, setFilter] = useState<DeviceFilter>(asked ?? "all");
  const [query, setQuery] = useState("");
  // Links to one device carry its id.
  const [selected, setSelected] = useState<number | null>(Number(start) || null);
  const [trusting, setTrusting] = useState(false);
  /** The row or map node whose details are open: it gets the focus back. */
  const opener = useRef<Element | null>(null);
  const open = (id: number) => {
    opener.current = document.activeElement;
    flushSync(() => setSelected(id));
    // In a narrow window the details take the place of the list.
    if (!opener.current?.checkVisibility()) document.querySelector("aside")?.focus();
  };
  const close = () => {
    flushSync(() => setSelected(null));
    if (opener.current instanceof HTMLElement) opener.current.focus();
  };

  const shown = useMemo(
    () => devices.filter((d) => passes(d, filter) && matches(d, query)),
    [devices, filter, query],
  );
  const device = devices.find((d) => d.id === selected) ?? null;
  const online = devices.filter((d) => d.online).length;
  const looking = devices.length === 0;
  const showAll = () => {
    setFilter("all");
    setQuery("");
  };
  const trusted = () => {
    // Nothing behind the dialog takes the focus while it is open.
    flushSync(() => {
      setTrusting(false);
      showAll();
    });
    // The button that opened it is gone.
    document.querySelector("main")?.focus();
  };

  return (
    <Page
      title="Devices"
      text={blocked ?? (looking ? "Everything on your network." : `${online} online, ${devices.length} known.`)}
      controls={
        <>
          <Segmented label="View" options={VIEWS} value={view} onChange={setView} />
          <ExportButton
            name="devices"
            header={["Name", "Status", "IP", "MAC", "Maker", "Type", "Hostname", "Trusted", "First seen", "Last seen"]}
            rows={() =>
              shown.map((d) => [
                displayName(d),
                d.online ? "Online" : "Offline",
                d.ip,
                d.mac,
                d.vendor,
                typeLabel[d.device_type],
                d.hostname,
                d.trusted ? "Yes" : "No",
                localStamp(d.first_seen),
                localStamp(d.last_seen),
              ])
            }
            disabled={shown.length === 0}
          />
        </>
      }
    >
      <div className="-mt-1 flex flex-wrap items-center gap-3">
        <div className="relative min-w-56 flex-1">
          <Search
            className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted"
            aria-hidden
          />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === "Escape" && setQuery("")}
            placeholder="Search by name, maker, address or type"
            aria-label="Search devices"
            className={`w-full max-w-md pl-9 ${field}`}
          />
        </div>
        <Segmented label="Show" options={DEVICE_FILTERS} value={filter} onChange={setFilter} />
        {filter === "untrusted" && shown.length > 0 && (
          <Button onClick={() => setTrusting(true)}>
            <ShieldCheck className="size-4" aria-hidden />
            Trust all {shown.length}
          </Button>
        )}
        <span role="status" className="sr-only">
          {query || filter !== "all" ? `${shown.length} devices shown` : ""}
        </span>
      </div>
      <LayoutGroup>
        <div className="flex items-start gap-6">
          <div className={`min-w-0 flex-1 ${device ? "max-md:hidden" : ""}`}>
            {view === "map" ? (
              <NetworkMap
                devices={shown}
                selectedId={selected}
                onOpen={open}
                empty={
                  blocked ? (
                    <>
                      Without a scan, no device shows as online.
                      <Button onClick={() => go("settings", "monitoring")}>Scan settings</Button>
                    </>
                  ) : looking ? (
                    "Looking for devices…"
                  ) : (
                    <>
                      The map shows devices that are online, and none of them matches.
                      <Button onClick={() => setView("list")}>Show the list</Button>
                    </>
                  )
                }
              />
            ) : blocked && looking ? (
              <Notice>
                {blocked}
                <Button onClick={() => go("settings", "monitoring")}>Scan settings</Button>
              </Notice>
            ) : looking || shown.length > 0 ? (
              <DeviceList devices={shown} selectedId={selected} onOpen={open} />
            ) : (
              <Notice>
                No device matches.
                <Button onClick={showAll}>Show all devices</Button>
              </Notice>
            )}
          </div>
          {device && (
            <DeviceDetail
              key={device.id}
              device={device}
              devices={devices}
              onClose={close}
              onMerged={setSelected}
            />
          )}
        </div>
      </LayoutGroup>
      {trusting && <TrustDialog devices={shown} onDone={trusted} onClose={() => setTrusting(false)} />}
    </Page>
  );
}
