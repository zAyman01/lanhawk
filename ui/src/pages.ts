import {
  Gauge,
  LayoutDashboard,
  MonitorSmartphone,
  PieChart,
  Activity,
  Settings,
  type LucideIcon,
} from "lucide-react";

export type PageId = "overview" | "devices" | "usage" | "speed" | "metrics" | "settings";

/** Opens a page. */
export type Go = (id: PageId) => void;

export interface Page {
  id: PageId;
  label: string;
  icon: LucideIcon;
}

export const pages: readonly Page[] = [
  { id: "overview", label: "Overview", icon: LayoutDashboard },
  { id: "devices", label: "Devices", icon: MonitorSmartphone },
  { id: "usage", label: "Usage", icon: PieChart },
  { id: "speed", label: "Speed", icon: Gauge },
  { id: "metrics", label: "Metrics", icon: Activity },
  { id: "settings", label: "Settings", icon: Settings },
];
