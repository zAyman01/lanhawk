import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { FallbackBanner } from "./components/FallbackBanner";
import { NavRail } from "./components/NavRail";
import { NetworkBanner } from "./components/NetworkBanner";
import { Onboarding } from "./components/Onboarding";
import { StatusBar } from "./components/StatusBar";
import { TitleBar } from "./components/TitleBar";
import { pageTransition } from "./motion";
import { pages, type Go, type PageId, type PageProps } from "./pages";
import { Overview } from "./pages/Overview";
import { setPrefs, usePrefs } from "./prefs";

/** Overview opens with the window; the others load when they are opened. */
const views: Record<PageId, React.ComponentType<PageProps>> = {
  overview: Overview,
  devices: lazy(async () => ({ default: (await import("./pages/Devices")).Devices })),
  usage: lazy(async () => ({ default: (await import("./pages/Usage")).Usage })),
  speed: lazy(async () => ({ default: (await import("./pages/Speed")).Speed })),
  metrics: lazy(async () => ({ default: (await import("./pages/Metrics")).Metrics })),
  activity: lazy(async () => ({ default: (await import("./pages/Activity")).Activity })),
  security: lazy(async () => ({ default: (await import("./pages/Security")).Security })),
  settings: lazy(async () => ({ default: (await import("./pages/Settings")).Settings })),
};

/** Ctrl+1 to Ctrl+8, in the order of the navigation. */
function usePageKeys(open: Go, enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
      const page = pages[Number(e.key) - 1];
      if (!page) return;
      e.preventDefault();
      open(page.id);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, enabled]);
}

export function App() {
  const [{ id, view }, setPage] = useState<{ id: PageId; view?: string }>({ id: "overview" });
  const [showGuide, setShowGuide] = useState(false);
  const main = useRef<HTMLElement>(null);
  const { lowEffects, onboarded } = usePrefs();
  const View = views[id];
  const showingSetup = !onboarded || showGuide;

  const [open] = useState<Go>(() => (id: PageId, view?: string) => setPage({ id, view }));
  // The link that was pressed goes away with its page, so the focus moves on.
  const [follow] = useState<Go>(() => (id: PageId, view?: string) => {
    setPage({ id, view });
    main.current?.focus();
  });
  usePageKeys(open, !showingSetup);

  const finishSetup = () => {
    if (!onboarded) setPrefs({ onboarded: true });
    setShowGuide(false);
  };

  return (
    // "user" honours prefers-reduced-motion everywhere.
    <MotionConfig reducedMotion={lowEffects ? "always" : "user"} transition={pageTransition}>
      <div className="flex h-full flex-col">
        <TitleBar />
        {showingSetup ? (
          <Onboarding reopened={onboarded} onDone={finishSetup} />
        ) : (
          <div className="flex min-h-0 flex-1">
            <NavRail active={id} onSelect={open} />
            <div className="flex min-w-0 flex-1 flex-col">
              <StatusBar go={open} />
              <FallbackBanner />
              <NetworkBanner />
              <main
                ref={main}
                tabIndex={-1}
                aria-label={pages.find((p) => p.id === id)?.label}
                className="relative flex-1 overflow-auto p-4 outline-none sm:p-8"
              >
                <AnimatePresence mode="wait" onExitComplete={() => main.current?.scrollTo(0, 0)}>
                  <motion.div
                    key={`${id} ${view ?? ""}`}
                    initial={{ opacity: 0, y: 8 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -8 }}
                  >
                    <ErrorBoundary>
                      <Suspense>
                        <View go={follow} view={view} onShowGuide={() => setShowGuide(true)} />
                      </Suspense>
                    </ErrorBoundary>
                  </motion.div>
                </AnimatePresence>
              </main>
            </div>
          </div>
        )}
      </div>
    </MotionConfig>
  );
}
