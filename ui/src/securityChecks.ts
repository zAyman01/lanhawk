// The security checks, kept current by the stores they read.

import { useEffect, useMemo } from "react";
import { useScanState } from "./networks";
import { useRouter } from "./router";
import { securityChecks, type Check } from "./security";
import { useDevices, useHelperState } from "./store";
import { reloadWifi, useWifi } from "./wifi";

/** Worst first. */
export function useSecurityChecks(): Check[] {
  const router = useRouter();
  const wifi = useWifi();
  const devices = useDevices();
  const scan = useScanState();
  const service = useHelperState().type !== "fallback";

  // Wi-Fi is pushed only in live mode. It may also change while the user is in
  // Windows Settings.
  useEffect(() => {
    reloadWifi();
    window.addEventListener("focus", reloadWifi);
    return () => window.removeEventListener("focus", reloadWifi);
  }, []);

  return useMemo(() => securityChecks({ router, wifi, devices, service, scan }), [router, wifi, devices, service, scan]);
}
