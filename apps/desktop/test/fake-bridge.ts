// A bridge without a native side. `CoreStub` keeps a list like the core does,
// so the page's model can be tested for what stays and what changes.

import type { Bridge, FileEvent, InstalledTheme, Problem, Result, ThemeReview } from "../src/ipc.ts";

export const MIDNIGHT: ThemeReview = {
  id: "dev.example.midnight",
  version: "1.2.0",
  name: "Midnight",
  description: "A quiet dark panel.",
  publisher: { name: "Fixture Author", url: "https://example.org" },
  license: "MIT",
  digest: "a".repeat(64),
  size: 20480,
  origin: "local",
  source_kind: "local-archive",
  source_locator: "C:\\Users\\someone\\Downloads\\midnight.glint",
  signing: "unsigned",
  platforms: ["windows", "linux"],
  host: "windows",
  permissions: [
    {
      id: "system.audio.write",
      role: "required",
      access: "write",
      sensitivity: "moderate",
      os_setting: true,
      reason: "Change the output volume and mute state.",
      granted: false,
    },
    {
      id: "surface.panel",
      role: "optional",
      access: "present",
      sensitivity: "low",
      os_setting: false,
      reason: "Show the panel surface (pinned desktop toolbar).",
      granted: false,
    },
  ],
  profile_id: "default",
  installed: false,
};

export function themeOf(review: ThemeReview, change: Partial<InstalledTheme> = {}): InstalledTheme {
  return {
    id: review.id,
    version: review.version,
    digest: review.digest,
    origin: review.origin,
    source_kind: review.source_kind,
    source_locator: review.source_locator,
    size: review.size,
    installed_at: 1_766_400_000,
    bundled: false,
    ...change,
  };
}

export const BUNDLED: InstalledTheme = {
  id: "official.default",
  version: "0.1.0",
  digest: "d".repeat(64),
  origin: "local",
  source_kind: "local-archive",
  source_locator: "bundled:official.default",
  size: 4096,
  installed_at: 1_766_300_000,
  bundled: true,
  profiles: ["default"],
};

export const INVALID: Problem = {
  code: "GLINT_PACKAGE_NOT_A_ZIP",
  category: "failure",
  message: "not a ZIP archive",
  failure: "invalid-archive",
};

const unused = async (): Promise<Result<never>> => {
  throw new Error("this test's bridge does not do that");
};

export function fakeBridge(own: Partial<Bridge> = {}): Bridge {
  return {
    status: async () => ({ state: "unreachable", problem: INVALID }),
    ping: async () => ({ state: "unreachable", problem: INVALID }),
    watchFiles: () => () => {},
    offerFile: unused,
    forgetFile: async () => ({ ok: true, value: null }),
    themes: async () => ({ ok: true, value: { packages: [], active: null } }),
    review: unused,
    importTheme: unused,
    activateTheme: unused,
    pinTheme: unused,
    removeTheme: unused,
    exportTheme: unused,
    ...own,
  };
}

/** Files by offer number: a review, or why the reader refuses it. */
export type Files = Record<number, ThemeReview | Problem>;

/** A core with a list of installed themes and nothing else. */
export class CoreStub {
  packages: InstalledTheme[] = [BUNDLED];
  calls: string[] = [];
  /** Offers the page let go of. */
  forgotten: number[] = [];
  readonly bridge: Bridge;

  constructor(files: Files) {
    const fail = (problem: Problem): Result<never> => ({ ok: false, problem });
    const missing = fail({ code: "GLINT_INSTALL_NOT_INSTALLED", category: "failure", message: "not installed" });
    this.bridge = fakeBridge({
      themes: async () => ({
        ok: true,
        value: { packages: [...this.packages], active: { profile_id: "default", digest: BUNDLED.digest, revision: 1 } },
      }),
      review: async (target) => {
        if (!("offer" in target)) return { ok: true, value: { ...MIDNIGHT, installed: true } };
        const file = files[target.offer];
        if (file === undefined || "code" in file) return fail(file ?? INVALID);
        return { ok: true, value: file };
      },
      forgetFile: async (offer) => {
        this.forgotten.push(offer);
        return { ok: true, value: null };
      },
      importTheme: async (offer, digest) => {
        this.calls.push(`import ${offer} ${digest.slice(0, 4)}`);
        const file = files[offer];
        if (file === undefined || "code" in file) return fail(file ?? INVALID);
        const theme = themeOf(file);
        this.packages.push(theme);
        return { ok: true, value: { package: theme, already_installed: false } };
      },
      pinTheme: async (digest, pinned) => {
        const theme = this.packages.find((entry) => entry.digest === digest);
        if (theme === undefined) return missing;
        theme.pinned = pinned;
        return { ok: true, value: theme };
      },
      removeTheme: async (digest, fallback) => {
        this.calls.push(`remove ${digest.slice(0, 4)} ${fallback}`);
        const theme = this.packages.find((entry) => entry.digest === digest);
        if (theme === undefined) return missing;
        if (theme.profiles && !fallback) {
          return fail({ code: "GLINT_INSTALL_IN_USE", category: "failure", message: "in use", profiles: theme.profiles });
        }
        this.packages = this.packages.filter((entry) => entry !== theme);
        return { ok: true, value: { id: theme.id, version: theme.version, digest, moved_profiles: theme.profiles } };
      },
      exportTheme: async () => ({
        ok: true,
        value: { id: MIDNIGHT.id, version: MIDNIGHT.version, path: "C:\\Users\\someone\\Downloads\\out.glint" },
      }),
    });
  }
}

export function offered(...names: string[]): FileEvent {
  return { kind: "offered", files: names.map((name, id) => ({ id, name })) };
}
