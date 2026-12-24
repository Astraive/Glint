// The words of the widget. Dates and numbers need none: Intl knows them.

const WORDS = {
  en: { noClock: "No clock here", battery: "Battery", charging: "Charging" },
  de: { noClock: "Hier gibt es keine Uhr", battery: "Akku", charging: "Lädt" },
  es: { noClock: "Aquí no hay reloj", battery: "Batería", charging: "Cargando" },
  fr: { noClock: "Pas d’horloge ici", battery: "Batterie", charging: "En charge" },
  ja: { noClock: "時計がありません", battery: "バッテリー", charging: "充電中" },
} as const;

/** The words for a language tag such as `de-AT`; English for one without any. */
export function wordsFor(locale: string): { language: string } & (typeof WORDS)[keyof typeof WORDS] {
  const language = locale.split("-")[0]?.toLowerCase() ?? "en";
  const known = language in WORDS ? (language as keyof typeof WORDS) : "en";
  return { language: known, ...WORDS[known] };
}
