// The manager's view of the core, as the Tauri commands in src-tauri return
// it (src-tauri/src/bridge.rs). Field names are the IPC wire names
// (crates/glint-ipc), forwarded unchanged.

import type { SurfaceBehavior, SurfacePlacement } from "@glint/types/surfaces";
import type { ProfileDocument } from "./customize/document.ts";

/** Why the core could not be read. Categories are never merged. */
export type ProblemCategory = "unsupported" | "permission-denied" | "unavailable" | "timeout" | "failure";

export interface Problem {
  /** Stable `GLINT_IPC_*`, `GLINT_STORAGE_*` or `GLINT_DESKTOP_*` code. */
  code: string;
  category: ProblemCategory;
  /** Human-readable detail; not stable. */
  message: string;
  /** Class in the installer error taxonomy (INS-006), if it has one. */
  failure?: string;
  /** The profiles that use a release that was not removed. */
  profiles?: string[];
  /** The profiles that no longer use a release whose removal then failed. */
  moved_profiles?: string[];
}

export interface StatusReply {
  lifecycle: string;
  daemon: string;
  pid: number;
  sequence: number;
  /** Connections the core did not serve since it started; counts only. */
  connections?: ConnectionCounts;
}

export interface ConnectionCounts {
  refused_busy: number;
  refused_client_limit: number;
  refused_user: number;
  timed_out: number;
}

export interface StateSummary {
  schema_version: number;
  installed_packages: number;
  database_recovered: boolean;
}

export interface ConfigSummary {
  user_config: string;
  diagnostics: number;
  use_default_fallback: boolean;
  /** The settings in effect (MGR-009); older cores omit them. */
  settings?: SettingsSummary;
}

export interface SettingsSummary {
  startup: string;
  auto_sync: boolean;
  cache_ttl_seconds: number;
  sources: { name: string; url: string; branch?: string; default: boolean }[];
}

export interface CapabilitySummary {
  adapter: string;
  generation: number;
  advertised: number;
  usable: number;
  discovery_error: string | null;
  /** Every advertised capability; omitted when there is none. */
  states?: CapabilityState[];
}

export interface CapabilityState {
  id: string;
  /** `supported`, `read-only`, `experimental` or the code that makes it unusable. */
  state: string;
}

export interface ThemeSummary {
  theme_id: string;
  version: string;
  origin: string;
  profile_id: string | null;
  revision: number | null;
  digest: string | null;
  fallback_reason: string | null;
  /** Class of the reason in the installer error taxonomy (INS-006), if it has one. */
  failure?: string;
  surfaces: string[];
  skipped: string[];
  /** Per-surface diagnostics (PRF-003); omitted when there are none. */
  resolution?: SurfaceResolution[];
}

/** Why one surface is what it is; see docs/architecture/profile-format.md. */
export interface SurfaceResolution {
  surface: string;
  source: string | null;
  override: string | null;
  host: string;
  capability: string;
  permissions: { id: string; granted: boolean }[];
  fallback: { from: string; reason: string; to: string | null } | null;
}

export interface WarningInfo {
  stage: string;
  code: string;
  message: string;
  /** Class in the installer error taxonomy (INS-006), if it has one. */
  failure?: string;
  /** The surface of the theme that is shown now, for a warning about one. */
  surface?: string;
}

export interface CoreSnapshot {
  lifecycle: string;
  daemon: string;
  pid: number;
  state: StateSummary | null;
  config: ConfigSummary | null;
  capabilities: CapabilitySummary | null;
  theme: ThemeSummary | null;
  warnings: WarningInfo[];
  shutdown_reason: string | null;
}

export type DaemonStatus =
  | {
      state: "connected";
      api_version: number;
      server: string;
      status: StatusReply;
      sequence: number;
      snapshot: CoreSnapshot;
    }
  | { state: "unreachable"; problem: Problem };

/** One installed release (`theme-list`). */
export interface InstalledTheme {
  id: string;
  version: string;
  digest: string;
  origin: string;
  source_kind: string;
  source_locator: string;
  size: number;
  /** Unix time in seconds. */
  installed_at: number;
  /** The default theme that comes with Glint. */
  bundled: boolean;
  /** Kept: it cannot be removed. Omitted when false. */
  pinned?: boolean;
  /** The profiles that use it. Omitted when there are none. */
  profiles?: string[];
  /** The version that the last update to it replaced, while there is a way back. */
  updated_from?: string;
}

export interface ActiveInfo {
  profile_id: string;
  digest: string;
  revision: number;
}

export interface ThemeList {
  packages: InstalledTheme[];
  active: ActiveInfo | null;
}

/** One permission a theme declares; `reason` is Glint's own text for it. */
export interface PermissionInfo {
  id: string;
  role: "required" | "optional";
  access: string;
  sensitivity: string;
  os_setting: boolean;
  reason: string;
  granted: boolean;
}

/** What this system does not offer of the declared permissions. */
export interface CapabilityNotice {
  id: string;
  role: "required" | "optional";
  status: "blocking" | "disabled" | "limited" | "fallback";
  reason: string;
}

/** What a package is and asks for (`theme-review`). */
export interface ThemeReview {
  id: string;
  version: string;
  name: string;
  description?: string;
  publisher: { name: string; email?: string; url?: string };
  license: string;
  digest: string;
  size: number;
  origin: string;
  source_kind: string;
  source_locator: string;
  signing: string;
  platforms: string[];
  host: string;
  permissions: PermissionInfo[];
  capability_notices?: CapabilityNotice[];
  profile_id: string;
  installed: boolean;
  /** The surfaces it has; older cores omit them. */
  surfaces?: string[];
}

/** One surface before and after an update; `effect` is why. */
export interface SurfaceChange {
  surface: string;
  /** `id@version`, or null when nothing supplies it. */
  before: string | null;
  after: string | null;
  effect: string;
  moved?: boolean;
  /** The capability this system lacks, when it would not be shown. */
  blocked?: string;
}

/** What an update changes, or changed (`theme-update`, INS-008). */
export interface ThemeUpdate {
  from: ThemeReview;
  to: ThemeReview;
  /** Permissions that need a yes, that it does not ask for any more, and that stay allowed. */
  added: string[];
  removed: string[];
  kept: string[];
  /** On the way back: allowed in `to` and not asked for by `from`. Off without a yes; once done, those that are allowed again. */
  restored: string[];
  profiles: { id: string; active: boolean; surfaces: SurfaceChange[] }[];
  /** False when this only says what would change. */
  applied: boolean;
  warnings?: string[];
}

/** What the source of an installed theme has. */
export type UpdateLook = { state: "no-source" | "current" | "changed" } | { state: "available"; offer: Offer; update: ThemeUpdate };

/** The user's yes to one exact package and to these permissions. */
export interface UpdateApproval {
  digest: string;
  permissions: string[];
}

/** What is at an address, before anything is downloaded (MGR-006). */
export interface SourceFound {
  kind: "theme" | "registry";
  /** The whole address. */
  address: string;
  /** The server that is asked. */
  host: string;
  source_kind: "registry" | "git" | "artifact-url";
  reference: string | null;
  directory: string | null;
  /** The theme's own claims, when they are known already. */
  id: string | null;
  version: string | null;
  /** What a registry calls itself, and how many themes it lists. */
  name: string | null;
  themes: number | null;
}

export interface ImportReply {
  package: InstalledTheme;
  already_installed: boolean;
}

export interface ActivationReply {
  package: InstalledTheme;
  active: ActiveInfo;
  warnings?: string[];
}

export interface RemoveReply {
  id: string;
  version: string;
  digest: string;
  /** Profiles that no longer use it. */
  moved_profiles?: string[];
  warnings?: string[];
}

export interface ExportReply {
  id: string;
  version: string;
  path: string;
}

export interface ProfileTheme {
  id: string;
  version: string;
}

/** One stored profile (`profile-list`, PRF-004). */
export interface Profile {
  id: string;
  name: string;
  active: boolean;
  revision: number;
  /** Null for the bundled default theme. */
  base_theme: ProfileTheme | null;
  /** The surfaces that come from another theme. */
  surfaces: Record<string, ProfileTheme>;
  /** The exact releases it is locked to. */
  locked: { id: string; version: string; digest: string }[];
}

export interface ProfileChange {
  profile: Profile;
  warnings?: string[];
}

/** A surface in the resolved plan (`ResolvedPlan::to_json`, docs/architecture/profile-format.md). */
export interface PlannedSurface {
  /** The layer whose theme supplies it. */
  layer: string;
  theme: { id: string; version: string; origin: string; digest: string };
  placement: SurfacePlacement;
  /** Set when the user's layout decides the placement. */
  placementLayer?: string;
  behavior: SurfaceBehavior;
  monitors: Record<string, { visible: boolean; layer: string; placement: SurfacePlacement }>;
  /** By the workspace's number, where the system has workspaces; without a placement it keeps the one it has. */
  workspaces?: Record<string, { visible: boolean; placement: SurfacePlacement | null }>;
  status: { state: "active" } | { state: "blocked"; capability: string };
  fallback?: { requested: string; theme: string; reason: string; to: string };
}

/** Something in the profile that the resolver did not honour. */
export interface Finding {
  code: string;
  severity: string;
  /** A JSON Pointer into `profile.json`. */
  pointer: string;
  surface: string | null;
}

export interface ResolvedPlan {
  colorScheme: string;
  tokens: Record<string, { value: string; layer: string; theme?: string }>;
  surfaces: Record<string, PlannedSurface>;
  diagnostics: Finding[];
}

/** What a profile gives on this computer (`profile-inspect`, MGR-007). */
export interface ProfileInspection {
  /** With the locks it has or would get. */
  profile: Profile;
  document: ProfileDocument;
  plan: ResolvedPlan;
  resolution?: SurfaceResolution[];
  /** The surfaces of every theme it names, by `id@version`. */
  offered?: Record<string, string[]>;
}

export interface RecoveryReply {
  /** False when nothing was interrupted. */
  recovered: boolean;
  restored: string[];
}

/** The parts of `glint doctor --json` that pages show; always redacted. */
export interface DoctorReport {
  redacted: boolean;
  overall: string;
  checks: { id: string; status: string; message: string }[];
  system: { os: string; arch: string; session: string; compositor: string | null };
  versions: {
    glint: string;
    ipcApi: { min: number; max: number };
    core: string | null;
    databaseSchema: number;
    manifestSchema: number;
  };
  installer: {
    pendingInstalls: number | null;
    pendingApplies: number | null;
    stagingEntries: number | null;
    trashEntries: number | null;
  } | null;
}

export interface Monitor {
  width: number;
  height: number;
  scale: number;
  /** What taskbars and docks leave free: x, y, width, height in physical pixels. */
  work?: [number, number, number, number];
  primary: boolean;
  /** Its own key in a profile, at every socket the same; null where the system does not say which monitor it is. */
  key?: string | null;
}

/** What `glint doctor` finds, the size of the cache and the monitors. */
export interface SystemReport {
  report: DoctorReport;
  /** Null when it cannot be read. */
  cache: { files: number; bytes: number } | null;
  /** Null when the system does not tell. */
  monitors: Monitor[] | null;
}

/** One theme as its registry lists it (`discover_list`, MGR-005). */
export interface ListedTheme {
  id: string;
  name: string;
  version: string;
  platforms: string[];
}

/** One configured registry and the newest version of every theme it lists. */
export interface RegistryList {
  /** Its name on this computer. */
  name: string;
  url: string;
  default: boolean;
  /** The registry that comes with Glint, by its address and never by a name. */
  official: boolean;
  /** What it calls itself; null without a list. */
  title: string | null;
  /** Null without a list; `stale` is a list that could not be refreshed. */
  state: "updated" | "unchanged" | "cached" | "stale" | null;
  /** When the registry last sent or confirmed it, in Unix seconds. */
  synced_at: number | null;
  /** Why there is no list, or why it is not current. */
  problem: Problem | null;
  themes: ListedTheme[];
}

export interface Discovered {
  /** The system the manager runs on. */
  host: string;
  /** The default one first. */
  registries: RegistryList[];
}

/** `cached` uses no network, `current` asks for what is out of date, `refresh` asks for all. */
export type DiscoverMode = "cached" | "current" | "refresh";

/** A theme on the simulated desktop of a preview. */
export interface PreviewDesktop {
  title: string;
  /** It stopped working too often, and the default theme is in its place. */
  safeMode: boolean;
  frames: { surface: string; shown: boolean }[];
  disabled: { surface: string; reason: string }[];
  warnings: string[];
}

/** What the open preview shows (`Preview::state` in glint-preview). */
export interface PreviewState {
  /** That this is no proof of anything on a real system. */
  disclaimer: string;
  platform: string;
  platforms: { id: string; name: string }[];
  desktops: PreviewDesktop[];
  refused: { what: string; reason: string; count: number }[];
  notes: string[];
}

/** A rectangle of this page in physical pixels. */
export interface Place {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** A file the user handed over. Its path stays with the native side. */
export interface Offer {
  id: number;
  name: string;
  /** Downloaded from the registry that comes with Glint. */
  official?: boolean;
}

export type FileEvent = { kind: "over" } | { kind: "left" } | { kind: "offered"; files: Offer[] };

export type Result<T> = { ok: true; value: T } | { ok: false; problem: Problem };

export type PingResult = { state: "connected"; round_trip_ms: number } | { state: "unreachable"; problem: Problem };

/** What the UI needs from the native side; tests pass a fake. */
export interface Bridge {
  status(): Promise<DaemonStatus>;
  ping(): Promise<PingResult>;
  /**
   * Hear of files dropped on the window or opened with it, from the ones that
   * waited on. One listener at a time; returns how to stop.
   */
  watchFiles(onEvent: (event: FileEvent) => void): () => void;
  /** Hand over a file chosen in the page's own dialog. */
  offerFile(name: string, content: Uint8Array): Promise<Result<Offer>>;
  /** The user does not want this file; its copy is deleted. */
  forgetFile(offer: number): Promise<Result<null>>;
  themes(): Promise<Result<ThemeList>>;
  review(target: { offer: number } | { digest: string }): Promise<Result<ThemeReview>>;
  /** Install a file on offer, only if it still has the reviewed digest. */
  importTheme(offer: number, digest: string): Promise<Result<ImportReply>>;
  activateTheme(digest: string): Promise<Result<ActivationReply>>;
  pinTheme(digest: string, pinned: boolean): Promise<Result<InstalledTheme>>;
  /** `fallback`: also when profiles use it; they get the default theme. */
  removeTheme(digest: string, fallback: boolean): Promise<Result<RemoveReply>>;
  /** Write it to the downloads folder. */
  exportTheme(digest: string): Promise<Result<ExportReply>>;
  /** The theme that was in use before. */
  revertTheme(): Promise<Result<ActivationReply>>;
  /** Ask where an installed theme came from for a newer version. One is put on offer, not installed. */
  lookForUpdate(digest: string): Promise<Result<UpdateLook>>;
  /**
   * Move the profiles to the version on offer, or without an offer back to the
   * version before. Without an approval this only says what would change.
   */
  updateTheme(digest: string, offer: number | null, approval: UpdateApproval | null): Promise<Result<ThemeUpdate>>;
  /** The default theme in a profile of its own. */
  safeMode(): Promise<Result<ActivationReply>>;
  /** Undo a theme change that was interrupted. */
  recover(): Promise<Result<RecoveryReply>>;
  profiles(): Promise<Result<{ profiles: Profile[] }>>;
  /** `theme`: a digest, or `default` for the theme that comes with Glint. */
  createProfile(profile: string, theme: string): Promise<Result<ProfileChange>>;
  /** `theme`: a digest, or null for the profile's own theme. */
  setSurface(profile: string, surface: string, theme: string | null): Promise<Result<ProfileChange>>;
  activateProfile(profile: string): Promise<Result<ActivationReply>>;
  /** What a profile gives, as it is stored or as `document` says. Stores nothing. */
  inspectProfile(profile: string, document?: ProfileDocument): Promise<Result<ProfileInspection>>;
  /** Replace a stored profile, if it still has the revision that was edited. */
  saveProfile(revision: number, document: ProfileDocument): Promise<Result<ProfileChange>>;
  /** What the configured registries list. Needs no core. */
  discover(mode: DiscoverMode): Promise<Result<Discovered>>;
  /** The preview image of one listed theme. */
  discoverPreview(registry: string, id: string, version: string): Promise<Result<ArrayBuffer>>;
  /** Download one listed theme as a file on offer; nothing is installed. */
  discoverGet(registry: string, id: string, version: string): Promise<Result<Offer>>;
  /** What is at an https address. Downloads no theme. */
  lookAtSource(address: string): Promise<Result<SourceFound>>;
  /** Download the theme there as a file on offer; nothing is installed. */
  getSource(address: string): Promise<Result<Offer>>;
  /** Add the registry there to the configuration, after its list was read. */
  addRegistry(name: string, address: string): Promise<Result<null>>;
  /** Ask the core to stop. */
  stopCore(): Promise<Result<boolean>>;
  /** Read by the pages that show it; nothing is sent anywhere. */
  systemReport(): Promise<Result<SystemReport>>;
  /** Write the redacted report to the downloads folder. */
  saveReport(): Promise<Result<{ path: string }>>;
  /**
   * One or two installed themes, by digest, on a simulated desktop in a window of
   * its own; `offer`: the update to show beside the first one.
   */
  openPreview(themes: string[], platform: string, offer?: number): Promise<Result<PreviewState>>;
  /** Null when no preview is open. */
  previewState(): Promise<Result<PreviewState | null>>;
  togglePreview(surface: string): Promise<Result<null>>;
  /** Where that window belongs on this page, or null for out of sight. */
  placePreview(place: Place | null): Promise<Result<null>>;
  /** Give it the keyboard. */
  focusPreview(): Promise<Result<null>>;
  closePreview(): Promise<Result<null>>;
}

/** Every command this page calls; the capability file allows exactly these. */
export const COMMANDS = [
  "daemon_status",
  "daemon_ping",
  "watch_files",
  "offer_file",
  "forget_file",
  "theme_list",
  "theme_review",
  "theme_import",
  "theme_use",
  "theme_pin",
  "theme_remove",
  "theme_export",
  "theme_revert",
  "theme_update_look",
  "theme_update",
  "safe_mode",
  "recover_apply",
  "profile_list",
  "profile_create",
  "profile_set_surface",
  "profile_use",
  "profile_inspect",
  "profile_save",
  "discover_list",
  "discover_preview",
  "discover_get",
  "source_look",
  "source_get",
  "registry_add",
  "core_stop",
  "system_report",
  "save_report",
  "preview_open",
  "preview_state",
  "preview_toggle",
  "preview_place",
  "preview_focus",
  "preview_close",
] as const;

export type Command = (typeof COMMANDS)[number];

/** Code used when the page is not running inside the manager window. */
export const BRIDGE_UNAVAILABLE = "GLINT_DESKTOP_BRIDGE_UNAVAILABLE";

/** Code used when the window's allow-list refused a command. */
export const COMMAND_REFUSED = "GLINT_DESKTOP_COMMAND_REFUSED";

/** The request header that names an offered file (FILE_NAME_HEADER in host.rs). */
export const FILE_NAME_HEADER = "glint-file-name";

export type Invoke = (
  command: Command,
  args?: Record<string, unknown> | Uint8Array,
  options?: { headers: Record<string, string> },
) => Promise<unknown>;

/** Makes the native channel that `watch_files` sends events to. */
export type OpenChannel = (onEvent: (event: FileEvent) => void) => unknown;

function isProblem(error: unknown): error is Problem {
  return typeof error === "object" && error !== null && "code" in error && "category" in error;
}

/**
 * What a rejected call means. A command that ran and failed rejects with a
 * `Problem`; the window's allow-list refuses with a text ("... not allowed
 * ..."); anything else means there is no native side.
 */
export function problemOf(command: string, error: unknown): Problem {
  if (isProblem(error)) return error;
  const text = String(error);
  const refused = /\bnot allowed\b/.test(text);
  if (refused) console.error(`glint-desktop: ${COMMAND_REFUSED}: refused the command ${command}`);
  return {
    code: refused ? COMMAND_REFUSED : BRIDGE_UNAVAILABLE,
    category: refused ? "permission-denied" : "unavailable",
    message: refused
      ? `the manager window may not call ${command}`
      : `the manager's native bridge did not answer: ${text}`,
  };
}

/**
 * The bridge over the allow-listed Tauri commands. A rejected call becomes an
 * `unreachable` answer or a `Problem`, never a fake success.
 */
export function commandBridge(invoke: Invoke, openChannel: OpenChannel): Bridge {
  async function call<T>(
    command: Command,
    args?: Parameters<Invoke>[1],
    options?: Parameters<Invoke>[2],
  ): Promise<Result<T>> {
    try {
      return { ok: true, value: (await invoke(command, args, options)) as T };
    } catch (error) {
      return { ok: false, problem: problemOf(command, error) };
    }
  }

  async function read<T>(command: Command): Promise<T | { state: "unreachable"; problem: Problem }> {
    const answer = await call<T>(command);
    return answer.ok ? answer.value : { state: "unreachable", problem: answer.problem };
  }

  let listener: ((event: FileEvent) => void) | null = null;
  let watching = false;
  const missed: FileEvent[] = [];

  return {
    status: () => read<DaemonStatus>("daemon_status"),
    ping: () => read<PingResult>("daemon_ping"),
    watchFiles(onEvent) {
      listener = onEvent;
      for (const event of missed.splice(0)) onEvent(event);
      if (!watching) {
        watching = true;
        const events = openChannel((event) => {
          if (listener) listener(event);
          else missed.push(event);
        });
        void call("watch_files", { events });
      }
      return () => {
        if (listener === onEvent) listener = null;
      };
    },
    offerFile: (name, content) =>
      // A header carries plain letters only; the name is a label, not a path.
      call("offer_file", content, { headers: { [FILE_NAME_HEADER]: name.replace(/[^\x20-\x7e]/g, "-") } }),
    forgetFile: (offer) => call("forget_file", { offer }),
    themes: () => call("theme_list"),
    review: (target) => call("theme_review", { ...target }),
    importTheme: (offer, digest) => call("theme_import", { offer, digest }),
    activateTheme: (digest) => call("theme_use", { digest }),
    pinTheme: (digest, pinned) => call("theme_pin", { digest, pinned }),
    removeTheme: (digest, fallback) => call("theme_remove", { digest, fallback }),
    exportTheme: (digest) => call("theme_export", { digest }),
    revertTheme: () => call("theme_revert"),
    lookForUpdate: (digest) => call("theme_update_look", { digest }),
    updateTheme: (digest, offer, approval) => call("theme_update", { digest, offer, approval }),
    safeMode: () => call("safe_mode"),
    recover: () => call("recover_apply"),
    profiles: () => call("profile_list"),
    createProfile: (profile, theme) => call("profile_create", { profile, theme }),
    setSurface: (profile, surface, theme) => call("profile_set_surface", { profile, surface, theme }),
    activateProfile: (profile) => call("profile_use", { profile }),
    inspectProfile: (profile, document) => call("profile_inspect", { profile, document: document ?? null }),
    saveProfile: (revision, document) => call("profile_save", { revision, document }),
    discover: (mode) => call("discover_list", { mode }),
    discoverPreview: (registry, id, version) => call("discover_preview", { registry, id, version }),
    discoverGet: (registry, id, version) => call("discover_get", { registry, id, version }),
    lookAtSource: (address) => call("source_look", { address }),
    getSource: (address) => call("source_get", { address }),
    addRegistry: (name, address) => call("registry_add", { name, address }),
    stopCore: () => call("core_stop"),
    systemReport: () => call("system_report"),
    saveReport: () => call("save_report"),
    openPreview: (themes, platform, offer) => call("preview_open", { themes, offer: offer ?? null, platform }),
    previewState: () => call("preview_state"),
    togglePreview: (surface) => call("preview_toggle", { surface }),
    placePreview: (place) => call("preview_place", { place }),
    focusPreview: () => call("preview_focus"),
    closePreview: () => call("preview_close"),
  };
}
