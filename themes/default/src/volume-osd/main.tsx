import { useAudio } from "@glint/sdk/react";
import { LevelDisplay } from "../shared/level.tsx";
import { show } from "../shared/page.tsx";

function VolumeDisplay() {
  const audio = useAudio();
  const reading = !("value" in audio)
    ? null
    : audio.value.muted
      ? ({ percent: 0, text: "Muted", state: "info" } as const)
      : { percent: audio.value.percent, text: `${audio.value.percent} %` };
  return <LevelDisplay level="volume" label="Volume" reading={reading} />;
}

show(<VolumeDisplay />);
