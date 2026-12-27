import {
  useAudio,
  useBattery,
  useClock,
  useGlint,
  useNetwork,
  useThemeContext,
  useWorkspaces,
} from "@glint/sdk/react";
import { show } from "../shared/page.tsx";
import "./panel.css";

/** Hyprland, Sway and Niri have workspaces that a program may ask for. */
function Workspaces() {
  const workspaces = useWorkspaces();
  // Windows and macOS offer none. The panel is complete without them.
  if (!("value" in workspaces)) return null;
  const { active, count } = workspaces.value;
  return (
    <fieldset className="workspaces" aria-label="Workspaces">
      {Array.from({ length: count }, (_, at) => at + 1).map((index) => (
        <button
          key={index}
          type="button"
          aria-label={`Workspace ${index}`}
          aria-current={index === active}
          disabled={workspaces.state !== "ready"}
          onClick={() => void workspaces.switchTo(index)}
        >
          {index}
        </button>
      ))}
    </fieldset>
  );
}

function Clock() {
  const clock = useClock();
  const context = useThemeContext();
  if (clock.state !== "ready") return <span />;
  const now = new Date(clock.value.unixSeconds * 1000);
  const locale = context.state === "ready" ? context.value.locale : undefined;
  return (
    <time dateTime={now.toISOString()}>
      {now.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}
    </time>
  );
}

/** Only what there is: a computer without a battery shows no empty one. */
function Readings() {
  const network = useNetwork();
  const audio = useAudio();
  const battery = useBattery();
  return (
    <span className="readings">
      {network.state === "ready" && <span>{network.value.online ? "Online" : "Offline"}</span>}
      {"value" in audio && (
        <span>{audio.value.muted ? "Muted" : `Volume ${audio.value.percent} %`}</span>
      )}
      {battery.state === "ready" && (
        <span>
          {battery.value.charging ? "Charging" : "Battery"} {battery.value.percent} %
        </span>
      )}
    </span>
  );
}

function Panel() {
  const glint = useGlint();
  return (
    <main className="panel" aria-label="Panel">
      <div>
        <button type="button" onClick={() => void glint.surfaces.toggle("launcher")}>
          <span className="drop" aria-hidden="true" /> Search
        </button>
        <Workspaces />
      </div>
      <Clock />
      <div className="end">
        <Readings />
        <button type="button" onClick={() => void glint.surfaces.toggle("control-center")}>
          Controls
        </button>
      </div>
    </main>
  );
}

show(<Panel />);
