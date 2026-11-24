import { useState } from "react";
import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import { pages, type PageId } from "./pages";
import { NavRail } from "./components/NavRail";
import { StatusBar } from "./components/StatusBar";
import { FallbackBanner } from "./components/FallbackBanner";
import { Devices } from "./pages/Devices";
import { Metrics } from "./pages/Metrics";
import { Speed } from "./pages/Speed";
import { Usage } from "./pages/Usage";
import { pageTransition } from "./motion";

export function App() {
  const [active, setActive] = useState<PageId>("overview");
  const page = pages.find((p) => p.id === active) ?? pages[0]!;

  return (
    // reducedMotion="user" honours prefers-reduced-motion everywhere.
    <MotionConfig reducedMotion="user" transition={pageTransition}>
      <div className="flex h-full">
        <NavRail active={active} onSelect={setActive} />
        <div className="flex min-w-0 flex-1 flex-col">
          <StatusBar />
          <FallbackBanner />
          <main className="relative flex-1 overflow-auto p-8">
            <AnimatePresence mode="wait">
              <motion.section
                key={page.id}
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -8 }}
                aria-labelledby={hasPage(page.id) ? undefined : "page-title"}
              >
                {page.id === "devices" ? (
                  <Devices />
                ) : page.id === "metrics" ? (
                  <Metrics />
                ) : page.id === "speed" ? (
                  <Speed />
                ) : page.id === "usage" ? (
                  <Usage />
                ) : (
                  <Placeholder title={page.label} blurb={page.blurb} />
                )}
              </motion.section>
            </AnimatePresence>
          </main>
        </div>
      </div>
    </MotionConfig>
  );
}

/** Pages that render their own labelled section. */
function hasPage(id: PageId): boolean {
  return id === "devices" || id === "metrics" || id === "speed" || id === "usage";
}

function Placeholder({ title, blurb }: { title: string; blurb: string }) {
  return (
    <>
      <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
        {title}
      </h1>
      <p className="mt-1 text-muted">{blurb}</p>
      <div className="mt-8 grid place-items-center rounded-card border border-dashed border-line bg-surface p-16 text-muted">
        Coming in a later milestone.
      </div>
    </>
  );
}
