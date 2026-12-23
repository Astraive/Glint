import type { BridgeError } from "@glint/sdk";
import { useAudio, useBattery, useNetwork, useWorkspaces } from "@glint/sdk/react";
import type { CSSProperties, ReactNode } from "react";
import { Dialog } from "../shared/dialog.tsx";
import { Battery, Network, Sound } from "../shared/icons.tsx";
import { show } from "../shared/page.tsx";
import "./control-center.css";

/** Says why a control is missing instead of showing one that does nothing. */
function Missing({ error, what }: { readonly error?: BridgeError; readonly what: string }) {
  return (
    <p className="muted">
      {error === undefined
        ? `Looking for ${what}…`
        : error.kind === "permission-denied"
          ? `You have not allowed this theme to use ${what}.`
          : `This computer offers no ${what} to Glint.`}
    </p>
  );
}

function Section({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  const id = `title-${title.toLowerCase()}`;
  return (
    <section aria-labelledby={id}>
      <h2 id={id}>{title}</h2>
      {children}
    </section>
  );
}

function Volume() {
  const audio = useAudio();
  if (!("value" in audio)) {
    return <Missing what="volume" {...("error" in audio && { error: audio.error })} />;
  }
  const { value, pending, writeError } = audio;
  // The slider follows the hand; the ring and the text show what is so.
  const wanted = pending?.percent ?? value.percent;
  const fixed = audio.state !== "ready";
  return (
    <>
      <div className="dial" style={{ "--level": `${value.percent}%` } as CSSProperties}>
        <span className="ring" aria-hidden="true" />
        <output className="level">{value.muted ? "Muted" : `${value.percent} %`}</output>
      </div>
      <div className="row">
        <button
          type="button"
          aria-label="Mute"
          aria-pressed={value.muted}
          disabled={fixed}
          onClick={() => void audio.setMuted(!value.muted)}
        >
          <Sound muted={value.muted} />
        </button>
        <input
          type="range"
          aria-label="Volume"
          min={0}
          max={100}
          value={wanted}
          aria-busy={pending !== null}
          disabled={fixed}
          onChange={(event) => void audio.setVolume(Number(event.target.value))}
        />
      </div>
      {writeError && (
        <p className="muted" role="status">
          The volume did not change.
        </p>
      )}
      {fixed && <p className="muted">The volume can be read but not changed.</p>}
    </>
  );
}

function Workspaces() {
  const workspaces = useWorkspaces();
  if (!("value" in workspaces)) return null;
  const { active, count } = workspaces.value;
  return (
    <Section title="Workspaces">
      <div className="spaces">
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
    </Section>
  );
}

function Computer() {
  const battery = useBattery();
  const network = useNetwork();
  if (battery.state !== "ready" && network.state !== "ready") return null;
  return (
    <Section title="Computer">
      <ul className="facts">
        {network.state === "ready" && (
          <li>
            <Network online={network.value.online} />
            {network.value.online ? "Online" : "Offline"}
          </li>
        )}
        {battery.state === "ready" && (
          <li>
            <Battery percent={battery.value.percent} />
            {battery.value.percent} %{battery.value.charging && ", charging"}
          </li>
        )}
      </ul>
    </Section>
  );
}

function ControlCenter() {
  return (
    <Dialog id="control-center" label="Control center" className="center">
      <Section title="Sound">
        <Volume />
      </Section>
      <Workspaces />
      <Computer />
    </Dialog>
  );
}

show(<ControlCenter />);
