import { useClock, useThemeContext } from "@glint/sdk/react";
import { show } from "../page.tsx";

function Clock() {
  const clock = useClock();
  const context = useThemeContext();
  if (clock.state !== "ready") {
    return (
      <main className="clock">
        <span className="muted">{clock.state === "loading" ? "…" : "No clock here"}</span>
      </main>
    );
  }
  const now = new Date(clock.value.unixSeconds * 1000);
  const locale = context.state === "ready" ? context.value.locale : undefined;
  return (
    <main className="clock">
      <time dateTime={now.toISOString()}>
        {now.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}
      </time>
      <span className="muted">
        {now.toLocaleDateString(locale, { weekday: "long", day: "numeric", month: "long" })}
      </span>
    </main>
  );
}

show(<Clock />);
