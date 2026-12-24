import { useGlint, useWorkspaces } from "@glint/sdk/react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { show, useEscape } from "../shared/page.tsx";
import "./launcher.css";

interface Action {
  readonly title: string;
  readonly run: () => Promise<unknown>;
}

function Launcher() {
  const glint = useGlint();
  const workspaces = useWorkspaces();
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEscape("launcher");
  useEffect(() => input.current?.focus(), []);

  // Only what works on this computer now. A theme cannot start programs, and it
  // must not look as if it could.
  const actions: Action[] = [
    { title: "Open the controls", run: () => glint.surfaces.toggle("control-center") },
    { title: "Hide or show the panel", run: () => glint.surfaces.toggle("panel") },
  ];
  if (workspaces.state === "ready") {
    for (let index = 1; index <= workspaces.value.count; index++) {
      actions.push({ title: `Go to workspace ${index}`, run: () => workspaces.switchTo(index) });
    }
  }
  const wanted = query.trim().toLowerCase();
  const found = actions.filter(({ title }) => title.toLowerCase().includes(wanted));

  const start = async (action: Action | undefined) => {
    if (!action) return;
    await action.run();
    await glint.surfaces.close("launcher");
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void start(found[0]);
  };

  return (
    <main className="sheet launcher">
      <form onSubmit={submit}>
        <input
          ref={input}
          aria-label="Search"
          placeholder="Search"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </form>
      <ul>
        {found.map((action) => (
          <li key={action.title}>
            <button type="button" onClick={() => void start(action)}>
              {action.title}
            </button>
          </li>
        ))}
      </ul>
      {found.length === 0 && (
        <p className="muted" role="status">
          Nothing here is called that.
        </p>
      )}
    </main>
  );
}

show(<Launcher />);
