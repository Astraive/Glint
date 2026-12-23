// The way in for a .glint file that is on this computer already.

import { FileInput, FileInputTrigger } from "@ui-sdk/react/file-input";

/** The chosen file moves on to the review at once, so the input holds none. */
const NO_FILES: File[] = [];

export interface ChooseFileProps {
  onChoose: (file: File) => void;
  /** A file with another ending. */
  onRefuse: (name: string) => void;
  /** The ID of the text that says why no file can be taken now, if so. */
  offBecause?: string;
}

export function ChooseFile({ onChoose, onRefuse, offBecause }: ChooseFileProps) {
  return (
    <FileInput
      accept=".glint"
      disabled={offBecause !== undefined}
      value={NO_FILES}
      onValueChange={([file]) => {
        if (file) onChoose(file);
      }}
      onReject={([rejected]) => {
        if (rejected) onRefuse(rejected.file.name);
      }}
    >
      <FileInputTrigger className="button" aria-describedby={offBecause}>
        Choose a file
      </FileInputTrigger>
    </FileInput>
  );
}
