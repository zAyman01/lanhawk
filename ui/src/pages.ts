import {
  Activity,
  Gauge,
  History,
  LayoutDashboard,
  MonitorSmartphone,
  PieChart,
  Settings,
  ShieldCheck,
  type LucideIcon,
} from "lucide-react";

export type PageId =
  | "overview"
  | "devices"
  | "usage"
  | "speed"
  | "metrics"
  | "activity"
  | "security"
  | "settings";

/** Opens a page, on one of its views if given. */
export type Go = (id: PageId, view?: string) => void;

export interface PageProps {
  go: Go;
  /** The view to start with; pages ignore what they do not know. */
  view?: string;
  /** Opens the setup guide without resetting first-run persistence. */
  onShowGuide?: () => void;
}

export interface PageLink {
  id: PageId;
  label: string;
  icon: LucideIcon;
}

export const pages: readonly PageLink[] = [
  { id: "overview", label: "Overview", icon: LayoutDashboard },
  { id: "devices", label: "Devices", icon: MonitorSmartphone },
  { id: "usage", label: "Usage", icon: PieChart },
  { id: "speed", label: "Speed", icon: Gauge },
  { id: "metrics", label: "Metrics", icon: Activity },
  { id: "activity", label: "Activity", icon: History },
  { id: "security", label: "Security", icon: ShieldCheck },
  { id: "settings", label: "Settings", icon: Settings },
];
