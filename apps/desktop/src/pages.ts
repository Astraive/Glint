// The manager's areas (brand and design language, "Glint app areas").
// An area that does not exist yet names the ticket that builds it instead of
// showing invented content.

export interface Area {
  id: string;
  title: string;
  summary: string;
  /** The ticket(s) that build the page, or null when it exists. */
  owner: string | null;
}

export const AREAS: readonly Area[] = [
  { id: "home", title: "Home", summary: "Core status read over local IPC.", owner: null },
  { id: "discover", title: "Discover", summary: "Official and custom registries, filters and previews.", owner: "MGR-005" },
  { id: "installed", title: "Installed", summary: "Installed themes, origins, versions, pin, remove and export.", owner: null },
  { id: "customize", title: "Customize", summary: "Profiles that mix themes per surface.", owner: null },
  { id: "preview", title: "Preview", summary: "Simulated safe desktop with capability emulation.", owner: null },
  { id: "integrations", title: "Integrations", summary: "OS-specific features, permissions and adapter diagnostics.", owner: null },
  { id: "developer", title: "Developer", summary: "Reload and manifest checks for a theme you are making. Until then, glint theme dev does it in a terminal.", owner: "MGR-EPIC" },
  { id: "settings", title: "Settings", summary: "Startup, privacy, sources, cache, recovery and debug.", owner: null },
];
