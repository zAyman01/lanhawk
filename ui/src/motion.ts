import type { Transition } from "framer-motion";

/** One shared easing and duration scale for every animation (spec 5). */
export const ease = [0.22, 1, 0.36, 1] as const;

export const duration = { fast: 0.15, base: 0.25, slow: 0.4 } as const;

export const pageTransition: Transition = { duration: duration.base, ease };
