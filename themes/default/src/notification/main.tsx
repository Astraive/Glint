import { useBattery, useGlint, useNetwork } from "@glint/sdk/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { show } from "../shared/page.tsx";
import { Sign, STATE_WORDS } from "../shared/signs.tsx";
import { batteryNotice, type Notice, networkNotice } from "./notices.ts";
import "./notification.css";

/** How long a message stays, as the catalog of surfaces has it. */
const SHOWN_MS = 5000;

/** Calls `changed` with the value before and now; not for the first one. */
function useChange<T>(value: T | null, changed: (before: T, now: T) => void): void {
  const last = useRef<T | null>(null);
  useEffect(() => {
    const before = last.current;
    last.current = value;
    if (before !== null && value !== null) changed(before, value);
  }, [value, changed]);
}

/** Nothing in here can be focused or pressed: a message never interrupts. */
function Notifications() {
  const glint = useGlint();
  const battery = useBattery();
  const network = useNetwork();
  const [notices, setNotices] = useState<readonly Notice[]>([]);
  const add = useCallback((notice: Notice | null) => {
    if (!notice) return;
    setNotices((shown) => [...shown.filter(({ source }) => source !== notice.source), notice]);
    setTimeout(() => setNotices((shown) => shown.filter((other) => other !== notice)), SHOWN_MS);
  }, []);

  useChange(
    battery.state === "ready" ? battery.value : null,
    useCallback((before, now) => add(batteryNotice(before, now)), [add]),
  );
  useChange(
    network.state === "ready" ? network.value.online : null,
    useCallback((before: boolean, now: boolean) => add(networkNotice(before, now)), [add]),
  );

  const any = notices.length > 0;
  useEffect(() => {
    if (!any) return;
    void glint.surfaces.show("notification");
    return () => void glint.surfaces.close("notification");
  }, [any, glint]);

  return (
    <main className="notices" aria-label="Messages from Glint" aria-live="polite">
      {notices.map((notice) => (
        <section
          key={`${notice.source} ${notice.title}`}
          className="notice"
          data-state={notice.state}
          aria-label={notice.title}
        >
          <span className="badge">
            <Sign state={notice.state} />
          </span>
          <div>
            <p className="notice-title">
              <span className="spoken">{STATE_WORDS[notice.state]}: </span>
              {notice.title}
            </p>
            <p className="muted">{notice.text}</p>
          </div>
        </section>
      ))}
    </main>
  );
}

show(<Notifications />);
