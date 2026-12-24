import { useBrightness } from "@glint/sdk/react";
import { LevelDisplay } from "../shared/level.tsx";
import { show } from "../shared/page.tsx";

function BrightnessDisplay() {
  const brightness = useBrightness();
  const reading =
    "value" in brightness
      ? { percent: brightness.value.percent, text: `${brightness.value.percent} %` }
      : null;
  return <LevelDisplay level="brightness" label="Brightness" reading={reading} />;
}

show(<BrightnessDisplay />);
