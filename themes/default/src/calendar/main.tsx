import { useClock, useThemeContext } from "@glint/sdk/react";
import { useState } from "react";
import { Dialog } from "../shared/dialog.tsx";
import { show } from "../shared/page.tsx";
import { firstWeekday, noon, today, weeksOf } from "./month.ts";
import "./calendar.css";

function Month({ now, locale }: { readonly now: Date; readonly locale: string }) {
  // Months away from the present one, so that a new month moves along.
  const [away, setAway] = useState(0);
  const shown = noon(now.getUTCFullYear(), now.getUTCMonth() + away, 1);
  const weeks = weeksOf(shown.getUTCFullYear(), shown.getUTCMonth(), firstWeekday(locale));
  const text = (date: Date, options: Intl.DateTimeFormatOptions) =>
    date.toLocaleDateString(locale, { ...options, timeZone: "UTC" });
  return (
    <>
      <p className="today">
        <time dateTime={now.toISOString().slice(0, 10)}>
          <span className="weekday">{text(now, { weekday: "long" })}</span>
          {text(now, { day: "numeric", month: "long" })}
        </time>
      </p>
      <div className="month">
        <h2 aria-live="polite">{text(shown, { month: "long", year: "numeric" })}</h2>
        <button type="button" disabled={away === 0} onClick={() => setAway(0)}>
          Today
        </button>
        <button type="button" aria-label="Previous month" onClick={() => setAway(away - 1)}>
          <span aria-hidden="true">‹</span>
        </button>
        <button type="button" aria-label="Next month" onClick={() => setAway(away + 1)}>
          <span aria-hidden="true">›</span>
        </button>
      </div>
      <table>
        <caption className="spoken">{text(shown, { month: "long", year: "numeric" })}</caption>
        <thead>
          <tr>
            {weeks[0]?.map(({ date }) => (
              <th key={date.getUTCDay()} scope="col" abbr={text(date, { weekday: "long" })}>
                {text(date, { weekday: "short" })}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {weeks.map((week) => (
            <tr key={week[0]?.date.getTime()}>
              {week.map(({ date, inMonth }) => (
                <td
                  key={date.getTime()}
                  className={inMonth ? undefined : "muted"}
                  aria-current={date.getTime() === now.getTime() ? "date" : undefined}
                >
                  {date.getUTCDate()}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

function Calendar() {
  const clock = useClock();
  const context = useThemeContext();
  const locale = context.state === "ready" ? context.value.locale : "en";
  return (
    <Dialog id="calendar" label="Calendar" className="calendar">
      {clock.state === "ready" ? (
        <Month now={today(clock.value.unixSeconds)} locale={locale} />
      ) : (
        <p className="muted">
          {clock.state === "loading" ? "Looking for the date…" : "Glint does not know the date now."}
        </p>
      )}
    </Dialog>
  );
}

show(<Calendar />);
