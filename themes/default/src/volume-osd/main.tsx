import { useAudio } from "@glint/sdk/react";
import { LevelDisplay } from "../shared/level.tsx";
import { show } from "../shared/page.tsx";

function VolumeDisplay() {
  const audio = useAudio();
  const reading =
    "value" in audio
      ? {
          percent: audio.value.muted ? 0 : audio.value.percent,
          text: audio.value.muted ? "Muted" : `${audio.value.percent} %`,
        }
      : null;
  return <LevelDisplay level="volume" label="Volume" reading={reading} />;
}

show(<VolumeDisplay />);
