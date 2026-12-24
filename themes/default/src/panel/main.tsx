import {
  useAudio,
  useBattery,
  useCapabilities,
  useGlint,
  useNetwork,
  useWorkspaces,
} from "@glint/sdk/react";
import { Battery, Network, Sound } from "../shared/icons.tsx";
import { show } from "../shared/page.tsx";
import { useTime } from "../shared/time.ts";
import "./panel.css";

function Workspaces() {
  const workspaces = useWorkspaces();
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

function Status() {
  const audio = useAudio();
  const battery = useBattery();
  const network = useNetwork();
  return (
    <>
      {network.state === "ready" && (
        <span className="reading">
          <Network online={network.value.online} />
          <span className="spoken">{network.value.online ? "Online" : "Offline"}</span>
        </span>
      )}
      {"value" in audio && (
        <span className="reading">
          <Sound muted={audio.value.muted} />
          <span className="spoken">Volume</span>
          {audio.value.muted ? "Muted" : `${audio.value.percent} %`}
        </span>
      )}
      {battery.state === "ready" && (
        <span className="reading">
          <Battery percent={battery.value.percent} />
          <span className="spoken">{battery.value.charging ? "Charging" : "Battery"}</span>
          {battery.value.percent} %
        </span>
      )}
    </>
  );
}

function Panel() {
  const glint = useGlint();
  const now = useTime();
  const calendar = useCapabilities("surface.calendar").stateOf("surface.calendar");
  const time = now && (
    <time dateTime={now.iso} title={now.date}>
      {now.time}
    </time>
  );
  return (
    <main className="panel" aria-label="Glint panel">
      <div className="side">
        <button type="button" onClick={() => void glint.surfaces.toggle("launcher")}>
          <span className="mark ring" aria-hidden="true" />
          Glint
        </button>
        <Workspaces />
      </div>
      {now && (calendar === "ready" ? (
        <button type="button" onClick={() => void glint.surfaces.toggle("calendar")}>
          <span className="spoken">Calendar</span>
          {time}
        </button>
      ) : (
        time
      ))}
      <div className="side end">
        <button type="button" onClick={() => void glint.surfaces.toggle("control-center")}>
          <span className="spoken">Control center</span>
          <Status />
          <span className="handle" aria-hidden="true" />
        </button>
      </div>
    </main>
  );
}

show(<Panel />);
