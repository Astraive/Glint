// Shared pure JSON and package path rules for the two validator stages.

const RESERVED_DEVICE_NAMES = [
  "con", "prn", "aux", "nul",
  "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
  "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

const encoder = new TextEncoder();
export const byteLength = (text: string): number => encoder.encode(text).length;

export const asciiLower = (text: string): string => text.replace(/[A-Z]/g, (c) => c.toLowerCase());

/** Order of Rust `String` keys: byte-wise UTF-8, i.e. by code point. */
export function compareUtf8(a: string, b: string): number {
  const x = [...a];
  const y = [...b];
  for (let i = 0; i < Math.min(x.length, y.length); i += 1) {
    const d = (x[i]?.codePointAt(0) ?? 0) - (y[i]?.codePointAt(0) ?? 0);
    if (d !== 0) return d;
  }
  return x.length - y.length;
}

/** RFC 6901 child pointer: `~` becomes `~0` and `/` becomes `~1`. */
export function child(parent: string, key: string): string {
  return `${parent}/${key.replaceAll("~", "~0").replaceAll("/", "~1")}`;
}

/** `[a-z0-9]+(-[a-z0-9]+)*` */
export function isIdSegment(segment: string): boolean {
  return /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(segment);
}

export function pathProblem(path: string, maxBytes: number): string | null {
  if (path === "") return "path must not be empty";
  if (byteLength(path) > maxBytes) return "path is too long";
  if (path.startsWith("/")) return "path must be relative to the package root";
  if (path.includes("\\")) return "use `/` as the separator; `\\` is not allowed";
  if (path.includes(":")) return "`:` is not allowed (drive letters, URLs and alternate data streams)";
  if (/[\p{Cc}*?"<>|]/u.test(path)) return "path contains a character that is not portable";
  for (const segment of path.split("/")) {
    if (segment === "") return "path must not contain empty segments or a trailing `/`";
    if (segment === "." || segment === "..") return "`.` and `..` segments are not allowed";
    if (segment.endsWith(".") || segment.endsWith(" ")) return "segments must not end with `.` or a space";
    const stem = segment.split(".")[0] ?? segment;
    if (RESERVED_DEVICE_NAMES.includes(asciiLower(stem))) return "segment is a reserved device name";
  }
  return null;
}
