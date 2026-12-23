import { useClock, useGlint, useWorkspaces } from "@glint/sdk/react";
import { show } from "../page.tsx";

function Clock() {
  const clock = useClock();
  // No clock yet is not twelve o'clock: show nothing until the host answers.
  if (clock.state !== "ready") return <span />;
  const now = new Date(clock.value.unixSeconds * 1000);
  return (
    <time dateTime={now.toISOString()}>
      {now.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}
    </time>
  );
}

function Workspaces() {
  const workspaces = useWorkspaces();
  if (!("value" in workspaces)) return <span className="muted">No workspaces here</span>;
  const { active, count } = workspaces.value;
  return (
    <div>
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
    </div>
  );
}

function Panel() {
  const glint = useGlint();
  return (
    <main className="panel" aria-label="Panel">
      <Workspaces />
      <Clock />
      <button
        type="button"
        className="end"
        onClick={() => void glint.surfaces.toggle("launcher")}
      >
        Search
      </button>
    </main>
  );
}

show(<Panel />);
