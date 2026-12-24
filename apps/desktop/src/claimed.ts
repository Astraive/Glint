// Words that a registry or a package says about itself (MGR-013). React shows
// them as text, never as markup. These two keep that text from pretending in
// other ways: by turning or hiding what is around it, or by its length.

/** Marks without a shape of their own: they turn, join, hide or tag text. */
const SHAPELESS = /[\p{Cc}\p{Cf}\p{Co}\p{Zl}\p{Zp}\u115F\u1160\u3164\uFFA0]+/gu;

/** `text` on one line, at most `max` characters long. */
export function claimed(text: string, max = 80): string {
  const plain = text
    .replace(/\s+/gu, " ")
    .replace(SHAPELESS, "")
    // Many accents on one letter grow over the lines above and below.
    .replace(/(\p{M}{2})\p{M}+/gu, "$1")
    .trim();
  const letters = Array.from(plain);
  return letters.length <= max ? plain : `${letters.slice(0, max - 1).join("").trimEnd()}…`;
}

/** An address a package gives. It is shown whole, because the end of one can be what matters, and it is never a link. */
export function claimedAddress(address: string): string {
  return claimed(address, Number.POSITIVE_INFINITY);
}
