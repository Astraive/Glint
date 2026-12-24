// The question about an address of the user's own (MGR-006): which one, and then
// what is there and who answers for it, before anything is downloaded.

import type { Ask } from "../AskDialog.tsx";
import { problemText } from "../installed/words.ts";
import type { Problem } from "../ipc.ts";
import { Rows } from "../parts.tsx";
import type { SourceQuestion } from "./model.ts";
import { foundFacts } from "./words.ts";

export interface SourceActions {
  onType: (change: Partial<Pick<SourceQuestion, "address" | "name">>) => void;
  onLook: () => Promise<void>;
  onTake: () => Promise<void>;
}

function Why({ problem }: { problem: Problem | null }) {
  return (
    <div aria-live="polite">
      {problem !== null && (
        <p className="review-warning">
          {problemText(problem)} <code>{problem.code}</code>
        </p>
      )}
    </div>
  );
}

export function sourceAsk({ address, found, name, problem }: SourceQuestion, { onType, onLook, onTake }: SourceActions): Ask {
  if (found === null) {
    return {
      title: "Which address?",
      description: "The https address of a Git repository with a theme or a registry, or of a .glint file. Glint asks its server what is there and downloads no theme yet.",
      details: (
        <>
          <label className="field">
            Address
            <input
              type="text"
              inputMode="url"
              value={address}
              onChange={(event) => onType({ address: event.currentTarget.value })}
              placeholder="https://github.com/someone/theme.git"
              autoComplete="off"
              spellCheck={false}
              maxLength={2048}
            />
          </label>
          <p>For a branch, tag or commit add #name, and for a folder in the repository :folder after it.</p>
          <Why problem={problem} />
        </>
      ),
      answers: [{ text: "Look there", act: onLook, disabled: address.trim() === "" }],
    };
  }
  const registry = found.kind === "registry";
  return {
    title: registry ? "Add this registry?" : "Download this theme?",
    description: "This is an external source. Only its owner decides what is there, and Glint has checked nobody's claims about it.",
    details: (
      <>
        <div className="section">
          <Rows rows={foundFacts(found)} />
        </div>
        {registry ? (
          <label className="field">
            Its name on this computer
            <input
              type="text"
              value={name}
              onChange={(event) => onType({ name: event.currentTarget.value })}
              autoComplete="off"
              spellCheck={false}
              maxLength={64}
            />
          </label>
        ) : (
          <p>You see what the theme asks for before it is installed.</p>
        )}
        <Why problem={problem} />
      </>
    ),
    answers: [registry ? { text: "Add the registry", act: onTake, disabled: name.trim() === "" } : { text: "Download and review", act: onTake }],
  };
}
