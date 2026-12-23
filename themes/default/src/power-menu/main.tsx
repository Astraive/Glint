import type { CapabilityId, GlintClient } from "@glint/sdk";
import { useCapabilities, useGlint } from "@glint/sdk/react";
import { useEffect, useId, useRef, useState } from "react";
import { Dialog } from "../shared/dialog.tsx";
import { show } from "../shared/page.tsx";
import { Sign } from "../shared/signs.tsx";
import "./power-menu.css";

interface Action {
  readonly title: string;
  readonly question: string;
  readonly warning: string;
  readonly needs: CapabilityId;
  readonly run: (glint: GlintClient) => Promise<{ readonly ok: boolean }>;
}

const LOSS = "Every app closes. What is not saved can be lost.";

const ACTIONS: readonly Action[] = [
  {
    title: "Sleep",
    question: "Put the computer to sleep?",
    warning: "Your apps stay open. Downloads and calls stop.",
    needs: "system.power.sleep",
    run: (glint) => glint.system.power.sleep(),
  },
  {
    title: "Restart",
    question: "Restart the computer?",
    warning: LOSS,
    needs: "system.power.shutdown",
    run: (glint) => glint.system.power.shutDown({ restart: true }),
  },
  {
    title: "Shut down",
    question: "Shut the computer down?",
    warning: LOSS,
    needs: "system.power.shutdown",
    run: (glint) => glint.system.power.shutDown(),
  },
];

/** Nothing happens before this is answered with the button that names the action. */
function Question({
  action,
  warningId,
  onCancel,
}: {
  readonly action: Action;
  readonly warningId: string;
  readonly onCancel: () => void;
}) {
  const glint = useGlint();
  const cancel = useRef<HTMLButtonElement>(null);
  const [state, setState] = useState<"asking" | "running" | "failed">("asking");
  // Enter must not confirm by accident, so the way back has the focus.
  useEffect(() => cancel.current?.focus(), []);
  const confirm = async () => {
    setState("running");
    const { ok } = await action.run(glint);
    if (!ok) return setState("failed");
    void glint.surfaces.close("power-menu");
    onCancel();
  };
  return (
    <>
      <h1 className="question">{action.question}</h1>
      <p className="warning" id={warningId}>
        <Sign state="warning" />
        {action.warning}
      </p>
      <p className="muted" role="status">
        {state === "failed" && `That did not work. ${action.title} did not happen.`}
      </p>
      <div className="answers">
        <button ref={cancel} type="button" onClick={onCancel}>
          Cancel
        </button>
        <button
          type="button"
          className="confirm"
          disabled={state === "running"}
          onClick={() => void confirm()}
        >
          {action.title}
        </button>
      </div>
    </>
  );
}

function PowerMenu() {
  const offered = useCapabilities("system.power.sleep", "system.power.shutdown");
  const [chosen, setChosen] = useState<Action | null>(null);
  const actions = ACTIONS.filter(({ needs }) => offered.stateOf(needs) === "ready");
  // Taken back while the question is open: the question goes too.
  const asked = chosen && actions.includes(chosen) ? chosen : null;
  // The choice that was asked about has the focus again after "Cancel".
  const menu = useRef<HTMLDivElement>(null);
  const last = useRef<Action | null>(null);
  const count = actions.length;
  const warningId = useId();
  useEffect(() => {
    if (asked) {
      last.current = asked;
      return;
    }
    const buttons = [...(menu.current?.querySelectorAll("button") ?? [])];
    const back = buttons.find((button) => button.textContent === last.current?.title);
    if (count > 0) (back ?? buttons[0])?.focus();
  }, [asked, count]);
  return (
    // The question and its warning are the dialog's name and description, or somebody
    // who hears the page would be told of "Cancel" alone.
    <Dialog
      key={asked?.title}
      id="power-menu"
      label={asked?.question ?? "Power"}
      describedBy={asked ? warningId : undefined}
      className="power"
    >
      {asked ? (
        <Question action={asked} warningId={warningId} onCancel={() => setChosen(null)} />
      ) : (
        <>
          <h1 className="question">Power</h1>
          {count === 0 && (
            <p className="muted">
              {offered.state === "loading"
                ? "Looking for what this computer offers…"
                : ACTIONS.some(({ needs }) => offered.stateOf(needs) === "permission-denied")
                  ? "You have not allowed this theme to turn the computer off."
                  : "This computer does not let Glint turn it off."}
            </p>
          )}
          <div ref={menu} className="actions">
            {actions.map((action) => (
              <button key={action.title} type="button" onClick={() => setChosen(action)}>
                {action.title}
              </button>
            ))}
          </div>
        </>
      )}
    </Dialog>
  );
}

show(<PowerMenu />);
