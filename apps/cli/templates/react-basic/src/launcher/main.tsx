import { useGlint, useWorkspaces } from "@glint/sdk/react";
import { useEffect, useRef, useState } from "react";
import { show } from "../page.tsx";

function Launcher() {
  const glint = useGlint();
  const workspaces = useWorkspaces();
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") void glint.surfaces.close("launcher");
    };
    document.addEventListener("keydown", close);
    return () => document.removeEventListener("keydown", close);
  }, [glint]);

  // What the launcher can do. Offer only what works now.
  const actions: { title: string; run: () => Promise<unknown> }[] = [
    { title: "Hide or show the panel", run: () => glint.surfaces.toggle("panel") },
  ];
  if (workspaces.state === "ready") {
    for (let index = 1; index <= workspaces.value.count; index++) {
      actions.push({
        title: `Go to workspace ${index}`,
        run: () => workspaces.switchTo(index),
      });
    }
  }
  const found = actions.filter(({ title }) => title.toLowerCase().includes(query.toLowerCase()));

  return (
    <main className="launcher">
      <input
        ref={input}
        aria-label="Search"
        placeholder="Search"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
      {found.map(({ title, run }) => (
        <button key={title} type="button" onClick={() => void run()}>
          {title}
        </button>
      ))}
      {found.length === 0 && <p className="muted">Nothing found.</p>}
    </main>
  );
}

show(<Launcher />);
