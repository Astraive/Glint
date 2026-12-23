// The words of the Settings page (MGR-009). Pure. A setting that this version
// of Glint stores but does not act on yet says so.

import type { DaemonStatus, DoctorReport, SettingsSummary, SystemReport } from "../ipc.ts";
import { sizeText } from "../installed/words.ts";
import { checkText } from "../integrations/words.ts";
import type { StatusRow } from "../status.ts";

/** What Glint collects and sends unless the user asks: nothing. */
export const PRIVACY = {
  usage: "None. Glint has no telemetry and sends nothing.",
  report: "Off until you save one. It stays on this computer, and your user name, folders and computer name are replaced in it.",
} as const;

/** What the page can say about the settings as a whole. */
export function leadText(status: DaemonStatus | null): string {
  const known = settingsOf(status) !== null ? "These settings are in effect now." : status === null ? "Asking the core for its settings." : "The settings in effect are not known now.";
  return `${known} To change one, edit config.toml in Glint's configuration folder; the core reads it when it starts.`;
}

export function startupRows(status: DaemonStatus | null): StatusRow[] {
  const settings = settingsOf(status);
  const pid = status?.state === "connected" ? status.snapshot.pid : null;
  return [
    { label: "Now", value: pid === null ? "not running" : `running (process ${pid})` },
    ...(settings ? [{ label: "Set to start", value: settings.startup === "manual" ? "when you start it" : "when you sign in" }] : []),
    { label: "In this version", value: "Glint does not start by itself yet. Start glint-daemon yourself." },
  ];
}

export function settingsOf(status: DaemonStatus | null): SettingsSummary | null {
  return (status?.state === "connected" && status.snapshot.config?.settings) || null;
}

/** Hosts under .invalid can never exist (RFC 2606). */
function isPlaceholder(url: string): boolean {
  return /^https:\/\/[^/]*\.invalid(?:[:/]|$)/.test(url);
}

export interface SourceView {
  name: string;
  about: string;
  url: string;
}

export function sourceViews(settings: SettingsSummary): SourceView[] {
  return settings.sources.map(({ name, url, branch, default: isDefault }) => ({
    name,
    url,
    about: [
      isDefault ? "The one Glint would ask first" : "Added in your configuration",
      ...(branch ? [`branch ${branch}`] : []),
      ...(isPlaceholder(url) ? ["a placeholder: it has no real address yet"] : []),
    ].join(", "),
  }));
}

function duration(seconds: number): string {
  for (const [size, unit] of [
    [86_400, "day"],
    [3600, "hour"],
    [60, "minute"],
  ] as const) {
    if (seconds >= size && seconds % size === 0) return plural(seconds / size, unit);
  }
  return plural(seconds, "second");
}

function plural(count: number, unit: string): string {
  return `${count} ${unit}${count === 1 ? "" : "s"}`;
}

export function refreshText({ auto_sync, cache_ttl_seconds }: SettingsSummary): string {
  return auto_sync ? `by itself, every ${duration(cache_ttl_seconds)}` : "only when you ask";
}

export function cacheRows({ cache, report }: SystemReport): StatusRow[] {
  const { installer } = report;
  const waiting = installer === null ? null : (installer.stagingEntries ?? 0) + (installer.trashEntries ?? 0);
  return [
    { label: "Size", value: cache === null ? "cannot be read" : cache.files === 0 ? "empty" : `${sizeText(cache.bytes)} in ${plural(cache.files, "file")}` },
    ...(waiting === null
      ? []
      : [{ label: "Left over", value: waiting === 0 ? "nothing" : `${waiting}, removed when Glint starts again` }]),
  ];
}

export function recoveryRows(report: DoctorReport, status: DaemonStatus | null): StatusRow[] {
  const database = checkText(report, "database");
  const recovery = checkText(report, "recovery");
  const config = status?.state === "connected" ? status.snapshot.config : null;
  return [
    ...(database ? [{ label: "Database", value: database }] : []),
    ...(recovery ? [{ label: "Changes", value: recovery }] : []),
    ...(config ? [{ label: "Configuration", value: CONFIG[config.user_config] ?? config.user_config }] : []),
  ];
}

const CONFIG: Record<string, string> = {
  absent: "the defaults; you have no config.toml",
  applied: "the defaults with your config.toml",
  rejected: "the defaults; your config.toml has a mistake and is not used",
};

/** Whether a theme change was cut off and can be undone. */
export function hasInterruptedChange(report: DoctorReport): boolean {
  return (report.installer?.pendingApplies ?? 0) > 0;
}

export function debugRows({ versions }: DoctorReport, status: DaemonStatus | null): StatusRow[] {
  const connected = status?.state === "connected" ? status : null;
  const counts = connected?.status.connections;
  return [
    { label: "Glint", value: versions.glint },
    { label: "Core", value: versions.core ?? "not running" },
    { label: "IPC API", value: `${versions.ipcApi.min} to ${versions.ipcApi.max}` },
    { label: "Database schema", value: String(versions.databaseSchema) },
    { label: "Theme schema", value: String(versions.manifestSchema) },
    ...(connected ? [{ label: "Sequence", value: String(connected.sequence) }] : []),
    ...(counts
      ? [
          {
            label: "Connections",
            value: `${counts.refused_busy + counts.refused_client_limit + counts.refused_user} refused, ${counts.timed_out} timed out`,
          },
        ]
      : []),
  ];
}
