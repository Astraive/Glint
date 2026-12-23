import { useClock, useThemeContext } from "@glint/sdk/react";

/** The host's time in the user's language, or `null` while there is none. */
export function useTime(): { time: string; date: string; iso: string } | null {
  const clock = useClock();
  const context = useThemeContext();
  if (clock.state !== "ready") return null;
  const now = new Date(clock.value.unixSeconds * 1000);
  const locale = context.state === "ready" ? context.value.locale : undefined;
  return {
    time: now.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" }),
    date: now.toLocaleDateString(locale, { weekday: "long", day: "numeric", month: "long" }),
    iso: now.toISOString(),
  };
}
