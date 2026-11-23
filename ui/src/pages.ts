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

export interface Page {
  id: PageId;
  label: string;
  icon: LucideIcon;
  blurb: string;
}

export const pages: readonly Page[] = [
  { id: "overview", label: "Overview", icon: LayoutDashboard, blurb: "Network health at a glance." },
  { id: "devices", label: "Devices", icon: MonitorSmartphone, blurb: "Everything on your network." },
  { id: "usage", label: "Usage", icon: PieChart, blurb: "Data use by app and by device." },
  { id: "speed", label: "Speed", icon: Gauge, blurb: "Speed tests and history." },
  { id: "metrics", label: "Metrics", icon: Activity, blurb: "Latency, jitter, loss, DNS and Wi-Fi." },
  { id: "settings", label: "Settings", icon: Settings, blurb: "Scanning, retention, theme and router." },
];
