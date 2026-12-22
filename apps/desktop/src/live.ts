// What the core and this computer say while a page that shows it is open.

import { useCallback, useEffect, useState } from "react";
import type { Bridge, DaemonStatus, Result, SystemReport } from "./ipc.ts";

/** How often a page asks the core again while it is shown. */
export const REFRESH_MS = 5000;

/** The core's status, asked again every few seconds, and a way to ask now. */
export function useCoreStatus(bridge: Bridge, initial: DaemonStatus | null = null): [DaemonStatus | null, () => Promise<void>] {
  const [status, setStatus] = useState<DaemonStatus | null>(initial);

  const refresh = useCallback(async () => {
    setStatus(await bridge.status());
  }, [bridge]);

  useEffect(() => {
    let live = true;
    const tick = async () => {
      const next = await bridge.status();
      if (live) setStatus(next);
    };
    void tick();
    const timer = setInterval(() => void tick(), REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [bridge]);

  return [status, refresh];
}

/** The diagnostics of this computer, read when the page opens or on request. */
export function useSystemReport(
  bridge: Bridge,
  initial: Result<SystemReport> | null = null,
): [Result<SystemReport> | null, () => Promise<void>] {
  const [system, setSystem] = useState<Result<SystemReport> | null>(initial);

  const refresh = useCallback(async () => {
    setSystem(await bridge.systemReport());
  }, [bridge]);

  useEffect(() => {
    let live = true;
    void bridge.systemReport().then((next) => {
      if (live) setSystem(next);
    });
    return () => {
      live = false;
    };
  }, [bridge]);

  return [system, refresh];
}
