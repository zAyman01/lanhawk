import { useEffect, useRef, useState } from "react";
import { animate, useReducedMotionConfig } from "framer-motion";
import { duration, ease } from "../motion";

/** A number that tweens to each new value; instant with reduced motion. */
export function TweenNumber({
  value,
  format,
}: {
  value: number | null;
  format: (n: number | null) => string;
}) {
  const reduce = useReducedMotionConfig();
  const [shown, setShown] = useState(value);
  const current = useRef(value);

  useEffect(() => {
    const from = current.current;
    const set = (n: number | null) => {
      current.current = n;
      setShown(n);
    };
    if (reduce || value === null || from === null) {
      set(value);
      return;
    }
    const c = animate(from, value, { duration: duration.slow, ease, onUpdate: set });
    return () => c.stop();
  }, [value, reduce]);

  return <>{format(shown)}</>;
}
