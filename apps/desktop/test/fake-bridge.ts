// A bridge without a native side. `CoreStub` keeps a list like the core does,
// so the page's model can be tested for what stays and what changes.

import type {
  Bridge,
  CapabilityState,
  CoreSnapshot,
  DaemonStatus,
  FileEvent,
  InstalledTheme,
  Problem,
  Result,
  SystemReport,
  ThemeReview,
} from "../src/ipc.ts";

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

/** What the core's own doctor says when it has no adapter. */
export const NO_FEATURES = "adapter headless advertises no usable capability; surfaces are skipped";

export const SYSTEM: SystemReport = {
  report: {
    redacted: true,
    overall: "warn",
    checks: [
      { id: "database", status: "ok", message: "schema 7, quick_check ok" },
      { id: "recovery", status: "ok", message: "no interrupted install, removal or apply" },
      { id: "capabilities", status: "warn", message: NO_FEATURES },
    ],
    system: { os: "windows", arch: "x86_64", session: "console", compositor: "dwm" },
    versions: { glint: "0.0.0", ipcApi: { min: 1, max: 1 }, core: "glint/0.0.0", databaseSchema: 7, manifestSchema: 1 },
    installer: { pendingInstalls: 0, pendingApplies: 0, stagingEntries: 0, trashEntries: 0 },
  },
  cache: { files: 0, bytes: 0 },
  monitors: [
    { width: 1920, height: 1080, scale: 1, primary: false },
    { width: 2560, height: 1440, scale: 1.5, primary: true },
  ],
};

/** A fresh core without an adapter, as the daemon starts today. */
export function running(change: Partial<CoreSnapshot> = {}): Extract<DaemonStatus, { state: "connected" }> {
  return {
    state: "connected",
    api_version: 1,
    server: "glint/0.0.0",
    status: {
      lifecycle: "ready",
      daemon: "serving",
      pid: 4242,
      sequence: 3,
      connections: { refused_busy: 1, refused_client_limit: 0, refused_user: 1, timed_out: 0 },
    },
    sequence: 3,
    snapshot: {
      lifecycle: "ready",
      daemon: "serving",
      pid: 4242,
      state: { schema_version: 7, installed_packages: 0, database_recovered: false },
      config: {
        user_config: "absent",
        diagnostics: 0,
        use_default_fallback: true,
        settings: {
          startup: "user-session",
          auto_sync: true,
          cache_ttl_seconds: 86_400,
          sources: [{ name: "official", url: "https://github.com/Astraive/glint-library.git", branch: "main", default: true }],
        },
      },
      capabilities: { adapter: "headless", generation: 1, advertised: 0, usable: 0, discovery_error: null },
      theme: {
        theme_id: "official.default",
        version: "0.1.0",
        origin: "bundled-default",
        profile_id: null,
        revision: null,
        digest: null,
        fallback_reason: "no-active-theme",
        surfaces: [],
        skipped: ["dock", "panel"],
        resolution: ["dock", "panel"].map((surface) => ({
          surface,
          source: "official.default@0.1.0",
          override: null,
          host: "headless",
          capability: "unknown-capability",
          permissions: [{ id: "system.audio.read", granted: false }],
          fallback: null,
        })),
      },
      warnings: [],
      shutdown_reason: null,
      ...change,
    },
  };
}

/** The same core with an adapter that offers `states`. */
export function withAdapter(states: CapabilityState[], usable: number): Extract<DaemonStatus, { state: "connected" }> {
  return running({ capabilities: { adapter: "windows", generation: 2, advertised: states.length, usable, discovery_error: null, states } });
}

export const DOWN: DaemonStatus = {
  state: "unreachable",
  problem: { code: "GLINT_IPC_UNAVAILABLE", category: "unavailable", message: "no endpoint record" },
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
    revertTheme: unused,
    lookForUpdate: unused,
    updateTheme: unused,
    safeMode: unused,
    recover: unused,
    profiles: async () => ({ ok: true, value: { profiles: [] } }),
    createProfile: unused,
    setSurface: unused,
    activateProfile: unused,
    inspectProfile: unused,
    saveProfile: unused,
    discover: async () => ({ ok: true, value: { host: "windows", registries: [] } }),
    discoverPreview: unused,
    discoverGet: unused,
    lookAtSource: unused,
    getSource: unused,
    addRegistry: unused,
    stopCore: unused,
    systemReport: async () => ({ ok: true, value: SYSTEM }),
    saveReport: unused,
    openPreview: unused,
    previewState: async () => ({ ok: true, value: null }),
    togglePreview: unused,
    placePreview: async () => ({ ok: true, value: null }),
    focusPreview: unused,
    closePreview: async () => ({ ok: true, value: null }),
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
