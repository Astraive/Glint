import { useAudio, useBattery, useNetwork } from "@glint/sdk/react";
import type { ReactNode } from "react";
import { show, useEscape } from "../shared/page.tsx";
import { missing } from "../shared/reading.tsx";
import "./control-center.css";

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
  const why = missing(audio, "volume");
  if (why !== null || !("value" in audio)) return <p className="muted">{why}</p>;
  // `pending` is where the hand is, `value` what the computer confirmed.
  const { value, pending, writeError } = audio;
  const fixed = audio.state !== "ready";
  return (
    <>
      <div className="volume">
        <input
          type="range"
          aria-label="Volume"
          min={0}
          max={100}
          disabled={fixed}
          value={pending?.percent ?? value.percent}
          onChange={(event) => void audio.setVolume(Number(event.target.value))}
        />
        <output>{value.muted ? "Muted" : `${value.percent} %`}</output>
      </div>
      <button
        type="button"
        aria-pressed={value.muted}
        disabled={fixed}
        onClick={() => void audio.setMuted(!value.muted)}
      >
        Mute
      </button>
      {fixed && <p className="muted">The volume can be read but not changed.</p>}
      {writeError && (
        <p className="muted" role="status">
          The volume did not change.
        </p>
      )}
    </>
  );
}

function Power() {
  const battery = useBattery();
  const why = missing(battery, "battery");
  if (why !== null || battery.state !== "ready") return <p className="muted">{why}</p>;
  const { percent, charging } = battery.value;
  return (
    <>
      <meter aria-label="Battery" min={0} max={100} value={percent} />
      <p>
        {percent} %{charging && ", charging"}
      </p>
    </>
  );
}

function Connection() {
  const network = useNetwork();
  const why = missing(network, "network state");
  if (why !== null || network.state !== "ready") return <p className="muted">{why}</p>;
  return <p>{network.value.online ? "Online" : "Offline"}</p>;
}

function ControlCenter() {
  useEscape("control-center");
  return (
    <main className="sheet" aria-label="Controls">
      <Section title="Sound">
        <Volume />
      </Section>
      <Section title="Battery">
        <Power />
      </Section>
      <Section title="Network">
        <Connection />
      </Section>
    </main>
  );
}

show(<ControlCenter />);
