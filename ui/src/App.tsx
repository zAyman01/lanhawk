import { useState } from "react";
import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import type { Go, PageId } from "./pages";
import { NavRail } from "./components/NavRail";
import { Onboarding } from "./components/Onboarding";
import { StatusBar } from "./components/StatusBar";
import { FallbackBanner } from "./components/FallbackBanner";
import { Devices } from "./pages/Devices";
import { Metrics } from "./pages/Metrics";
import { Overview } from "./pages/Overview";
import { Settings } from "./pages/Settings";
import { Speed } from "./pages/Speed";
import { Usage } from "./pages/Usage";
import { pageTransition } from "./motion";
import { usePrefs } from "./prefs";

const views: Record<PageId, React.ComponentType<{ go: Go }>> = {
  overview: Overview,
  devices: Devices,
  usage: Usage,
  speed: Speed,
  metrics: Metrics,
  settings: Settings,
};

export function App() {
  const [active, setActive] = useState<PageId>("overview");
  const { lowEffects, onboarded } = usePrefs();
  const View = views[active];

  return (
    // "user" honours prefers-reduced-motion everywhere.
    <MotionConfig reducedMotion={lowEffects ? "always" : "user"} transition={pageTransition}>
      <div className="flex h-full">
        <NavRail active={active} onSelect={setActive} />
        <div className="flex min-w-0 flex-1 flex-col">
          <StatusBar go={setActive} />
          <FallbackBanner />
          <main className="relative flex-1 overflow-auto p-8">
            <AnimatePresence mode="wait">
              <motion.div
                key={active}
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -8 }}
              >
                <View go={setActive} />
              </motion.div>
            </AnimatePresence>
          </main>
        </div>
      </div>
      {!onboarded && <Onboarding />}
    </MotionConfig>
  );
}
