import {
  Camera,
  CircleHelp,
  Cpu,
  Gamepad2,
  Laptop,
  Printer,
  Router,
  Smartphone,
  Speaker,
  Tablet,
  Tv,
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
  iot: Cpu,
  unknown: CircleHelp,
};

export function DeviceIcon({ type, className = "size-5" }: { type: DeviceType; className?: string }) {
  const Icon = icons[type];
  return <Icon className={`shrink-0 ${className}`} aria-hidden />;
}
