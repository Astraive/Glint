// The small part every page model shares: a state that React can subscribe
// to, and the plate that says what came of the last action.

import type { Problem, Result } from "./ipc.ts";

/** What came of the last action. */
export type Notice =
  | { kind: "done"; text: string }
  /** `facts`: what is still as it was, when it was looked up. */
  | { kind: "failed"; text: string; problem: Problem; facts?: string[] };

/** What saving a report came to; several pages offer it. */
export function reportNotice(saved: Result<{ path: string }>): Notice {
  return saved.ok
    ? { kind: "done", text: `Saved to ${saved.value.path}. Look through it before you share it.` }
    : { kind: "failed", text: "The report was not saved.", problem: saved.problem };
}

export class Store<S extends { notice: Notice | null }> {
  #state: S;
  #listeners = new Set<() => void>();

  constructor(state: S) {
    this.#state = state;
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  readonly snapshot = (): S => this.#state;

  protected set(change: Partial<S>): void {
    this.#state = { ...this.#state, ...change };
    for (const listener of this.#listeners) listener();
  }

  /** Say what `answer` means. `done` is only called when it worked. */
  protected report<T>(answer: Result<T>, failed: string, done: (value: T) => string): void {
    if (answer.ok) this.note({ kind: "done", text: done(answer.value) });
    else this.note({ kind: "failed", text: failed, problem: answer.problem });
  }

  protected note(notice: Notice | null): void {
    this.set({ notice } as Partial<S>);
  }
}
