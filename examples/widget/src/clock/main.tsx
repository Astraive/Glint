import { connectGlint } from "@glint/sdk";
import { GlintProvider, useBattery, useClock, useThemeContext } from "@glint/sdk/react";
import type { CSSProperties } from "react";
import { createRoot } from "react-dom/client";
import { wordsFor } from "./words.ts";
import "./clock.css";

function Clock() {
  const clock = useClock();
  const battery = useBattery();
  const context = useThemeContext();
  // The system's language, or the browser's until the host answers.
  const locale = context.state === "ready" ? context.value.locale : navigator.language;
  const words = wordsFor(locale);

  if (clock.state !== "ready") {
    return (
      <main className="clock" lang={words.language}>
        <span className="muted">{clock.state === "loading" ? "…" : words.noClock}</span>
      </main>
    );
  }
  const now = new Date(clock.value.unixSeconds * 1000);
  // The packaged font has the digits 0 to 9 only.
  const time = now.toLocaleTimeString(locale, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
    numberingSystem: "latn",
  });
  return (
    <main
      className="clock"
      lang={words.language}
      style={{ "--minute": now.getMinutes() + now.getSeconds() / 60 } as CSSProperties}
    >
      <span className="ring" aria-hidden="true" />
      <time dateTime={now.toISOString()}>{time}</time>
      <span lang={locale}>
        {now.toLocaleDateString(locale, { weekday: "long", day: "numeric", month: "long" })}
      </span>
      {battery.state === "ready" && (
        <span className="muted">
          {battery.value.charging ? words.charging : words.battery} {battery.value.percent} %
        </span>
      )}
    </main>
  );
}

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <GlintProvider client={connectGlint()}>
      <Clock />
    </GlintProvider>,
  );
}
