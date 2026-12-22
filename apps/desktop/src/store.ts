// The small part every page model shares: a state that React can subscribe
// to, and the plate that says what came of the last action.

import type { Problem, Result } from "./ipc.ts";

/** What came of the last action. */
export type Notice = { kind: "done"; text: string } | { kind: "failed"; text: string; problem: Problem };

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
