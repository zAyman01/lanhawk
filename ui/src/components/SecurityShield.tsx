import { ShieldAlert, ShieldCheck, ShieldQuestionMark } from "lucide-react";
import { overall, type Check } from "../security";

const LOOK = {
  bad: { icon: ShieldAlert, tone: "text-bad" },
  warn: { icon: ShieldAlert, tone: "text-warn" },
  ok: { icon: ShieldCheck, tone: "text-good" },
  unknown: { icon: ShieldQuestionMark, tone: "text-muted" },
} as const;

/** The result of all checks at a glance; the sentence beside it says the same. */
export function SecurityShield({ checks, className }: { checks: readonly Check[]; className: string }) {
  const { icon: Icon, tone } = LOOK[overall(checks)];
  return <Icon className={`shrink-0 ${tone} ${className}`} aria-hidden />;
}
