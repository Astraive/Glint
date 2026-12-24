import { useCapabilities, useGlint, useWorkspaces } from "@glint/sdk/react";
import type { ReactNode } from "react";
import { Calendar, Center, Power, Search, Spaces } from "../shared/icons.tsx";
import { show } from "../shared/page.tsx";
import "./dock.css";

/**
 * A bar of what Glint itself can open. It floats beside the system's own taskbar
 * or dock, which stays as it is, and it lists no windows: no system tells Glint
 * about them yet.
 */
function Dock() {
  const glint = useGlint();
  const workspaces = useWorkspaces();
  const offered = useCapabilities(
    "surface.launcher",
    "surface.control-center",
    "surface.calendar",
    "surface.workspace-switcher",
    "surface.power-menu",
  );
  const items: { id: keyof typeof SURFACES; title: string; icon: ReactNode; more?: string }[] = [
    { id: "launcher", title: "Launcher", icon: <Search /> },
    { id: "control-center", title: "Control center", icon: <Center /> },
    { id: "calendar", title: "Calendar", icon: <Calendar /> },
  ];
  if ("value" in workspaces) {
    const { active, count } = workspaces.value;
    items.push({
      id: "workspace-switcher",
      title: "Workspaces",
      icon: <Spaces />,
      more: `${active} of ${count}`,
    });
  }
  items.push({ id: "power-menu", title: "Power", icon: <Power /> });
  const shown = items.filter(({ id }) => offered.stateOf(SURFACES[id]) === "ready");
  if (shown.length === 0) return null;
  return (
    <main aria-label="Glint dock" className="dock">
      {shown.map(({ id, title, icon, more }) => (
        <button key={id} type="button" title={title} onClick={() => void glint.surfaces.toggle(id)}>
          {icon}
          <span className="spoken">{title}</span>
          {more && <span className="count">{more}</span>}
        </button>
      ))}
    </main>
  );
}

const SURFACES = {
  launcher: "surface.launcher",
  "control-center": "surface.control-center",
  calendar: "surface.calendar",
  "workspace-switcher": "surface.workspace-switcher",
  "power-menu": "surface.power-menu",
} as const;

show(<Dock />);
