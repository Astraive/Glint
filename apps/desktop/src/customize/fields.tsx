// The small pieces of the profile editor.

import { useEffect, useId, useState } from "react";
import type { Finding } from "../ipc.ts";
import { ToneText } from "../parts.tsx";
import { findingText } from "./words.ts";

export interface FieldProps {
  label: string;
  value: string;
  type?: "text" | "number";
  /** The value can be long, like a list of fonts: it wraps instead of being cut off. */
  long?: boolean;
  /** The ID of what else is said about it. */
  describedBy?: string;
  /** Called with a new value once the user is done: on Enter or on leaving. */
  onCommit: (value: string) => void;
}

/** One value to type. Nothing happens while the user is still typing. */
export function Field({ label, value, type = "text", long = false, describedBy, onCommit }: FieldProps) {
  const id = useId();
  const [text, setText] = useState(value);
  // The value can change from elsewhere, or be held to a limit.
  useEffect(() => setText(value), [value]);
  const commit = () => {
    const wanted = text.trim();
    if (wanted !== value && wanted !== "") onCommit(wanted);
    if (wanted === "" || type === "number") setText(value);
  };
  const box = {
    id,
    value: text,
    "aria-describedby": describedBy,
    autoComplete: "off",
    spellCheck: false,
    maxLength: 256,
    onBlur: commit,
    onChange: (event: { currentTarget: { value: string } }) => setText(event.currentTarget.value),
    onKeyDown: (event: { key: string; preventDefault: () => void }) => {
      if (event.key !== "Enter") return;
      // It stays one value, also where it is shown on several lines.
      event.preventDefault();
      commit();
    },
  };
  return (
    <label className="field" htmlFor={id}>
      {label}
      {long ? <textarea rows={1} {...box} /> : <input type={type} min={type === "number" ? 0 : undefined} {...box} />}
    </label>
  );
}

/** What the resolver did not honour, next to where the user asked for it. */
export function Findings({ items, id }: { items: readonly Finding[]; id?: string }) {
  if (items.length === 0) return null;
  return (
    <ul className="facts" id={id}>
      {[...new Map(items.map((item) => [item.code, item])).values()].map((item) => (
        <li key={item.code}>
          <ToneText tone="attention" text={findingText(item)} />
          <code>{item.code}</code>
        </li>
      ))}
    </ul>
  );
}
