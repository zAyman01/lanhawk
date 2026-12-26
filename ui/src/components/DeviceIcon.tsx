import {
  Camera,
  CircleHelp,
  Cpu,
  Gamepad2,
  Laptop,
  Network,
  Printer,
  Router,
  Server,
  Smartphone,
  Speaker,
  Tablet,
  Tv,
  Watch,
  type LucideIcon,
} from "lucide-react";
import type { DeviceType } from "../types";

const icons: Record<DeviceType, LucideIcon> = {
  router: Router,
  pc: Laptop,
  phone: Smartphone,
  tablet: Tablet,
  tv: Tv,
  printer: Printer,
  speaker: Speaker,
  camera: Camera,
  console: Gamepad2,
  watch: Watch,
  server: Server,
  network: Network,
  iot: Cpu,
  unknown: CircleHelp,
};

export function DeviceIcon({ type, className = "size-5" }: { type: DeviceType; className?: string }) {
  const Icon = icons[type];
  return <Icon className={`shrink-0 ${className}`} aria-hidden />;
}
