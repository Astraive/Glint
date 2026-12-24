// The days of a month as weeks. All dates are at noon UTC, so that no change of
// the clock can skip or repeat one.

export interface Day {
  readonly date: Date;
  readonly inMonth: boolean;
}

const DAY_MS = 86_400_000;

export const noon = (year: number, month: number, day: number): Date =>
  new Date(Date.UTC(year, month, day, 12));

/** The day it is for the user, whatever the time zone. */
export function today(unixSeconds: number): Date {
  const now = new Date(unixSeconds * 1000);
  return noon(now.getFullYear(), now.getMonth(), now.getDate());
}

/** 1 is Monday and 7 is Sunday, as `Intl` counts them. */
export function firstWeekday(locale: string): number {
  const info = new Intl.Locale(locale) as Intl.Locale & {
    getWeekInfo?(): { readonly firstDay: number };
  };
  return info.getWeekInfo?.().firstDay ?? 1;
}

/** Whole weeks that hold every day of the month. */
export function weeksOf(year: number, month: number, first: number): readonly (readonly Day[])[] {
  const start = noon(year, month, 1);
  const before = (start.getUTCDay() - first + 7) % 7;
  const weeks: Day[][] = [];
  for (let at = -before; ; at += 7) {
    const week = Array.from({ length: 7 }, (_, day) => {
      const date = new Date(start.getTime() + (at + day) * DAY_MS);
      return { date, inMonth: date.getUTCMonth() === start.getUTCMonth() };
    });
    if (weeks.length > 0 && !week.some(({ inMonth }) => inMonth)) return weeks;
    weeks.push(week);
  }
}
