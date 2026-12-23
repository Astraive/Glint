// What the Installed page knows and does, without React: the list the core
// reports, the files waiting for a review, the question being asked and what
// came of the last action. Every action goes to the core over the bridge, the
// same operations `glint theme` uses, and the list is read again afterwards,
// so the page never shows a change that did not happen.

import type { Bridge, FileEvent, InstalledTheme, Offer, Problem, Result, ThemeList, ThemeReview } from "../ipc.ts";
import { movedText } from "./words.ts";

/** The question a dialog asks before anything changes. */
export type Question =
  | { kind: "install"; offer: Offer; review: ThemeReview }
  | { kind: "use"; review: ThemeReview }
  | { kind: "remove"; theme: InstalledTheme };

/** What came of the last action. */
export type Notice = { kind: "done"; text: string } | { kind: "failed"; text: string; problem: Problem };

export interface InstalledState {
  /** The last list the core gave; null before the first one. */
  list: ThemeList | null;
  /** Why the list could not be read just now. */
  problem: Problem | null;
  /** Files are being dragged over the window. */
  dragging: boolean;
  /** The file being read for its review. */
  reading: string | null;
  question: Question | null;
  notice: Notice | null;
}

/** Code for a chosen file with another ending. */
export const NOT_A_PACKAGE = "GLINT_DESKTOP_NOT_A_PACKAGE";

const EMPTY: InstalledState = {
  list: null,
  problem: null,
  dragging: false,
  reading: null,
  question: null,
  notice: null,
};

export class InstalledModel {
  #bridge: Bridge;
  #state: InstalledState;
  #listeners = new Set<() => void>();
  #queue: Offer[] = [];
  /** The question whose answer is being carried out. */
  #answering: Question | null = null;
  #loading = 0;

  constructor(bridge: Bridge, initial: Partial<InstalledState> = {}) {
    this.#bridge = bridge;
    this.#state = { ...EMPTY, ...initial };
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  readonly snapshot = (): InstalledState => this.#state;

  #set(change: Partial<InstalledState>): void {
    this.#state = { ...this.#state, ...change };
    for (const listener of this.#listeners) listener();
  }

  /** Read the list from the core. What was last known stays when it fails. */
  async load(): Promise<void> {
    this.#loading += 1;
    const turn = this.#loading;
    const answer = await this.#bridge.themes();
    if (turn !== this.#loading) return; // a newer question is on its way
    this.#set(answer.ok ? { list: answer.value, problem: null } : { problem: answer.problem });
  }

  /** Files dragged over, dropped on or opened with the window. */
  onFiles(event: FileEvent): void {
    this.#set({ dragging: event.kind === "over" });
    if (event.kind === "offered") {
      this.#set({ notice: null });
      this.#queue.push(...event.files);
      void this.#reviewNext();
    }
  }

  /** A file chosen in the page's own dialog. */
  async choose(file: { name: string; arrayBuffer(): Promise<ArrayBuffer> }): Promise<void> {
    this.#set({ notice: null });
    const offer = await this.#bridge.offerFile(file.name, new Uint8Array(await file.arrayBuffer()));
    if (offer.ok) this.onFiles({ kind: "offered", files: [{ ...offer.value, name: file.name }] });
    else this.#fail(`${file.name} was not read.`, offer.problem);
  }

  /** A chosen file that is no theme package at all. */
  refuse(name: string): void {
    this.#fail(`${name} was not installed. Nothing changed.`, {
      code: NOT_A_PACKAGE,
      category: "failure",
      message: "Choose a file whose name ends in .glint.",
    });
  }

  /** One file at a time, and never over a question that is open. */
  async #reviewNext(): Promise<void> {
    if (this.#state.question !== null || this.#state.reading !== null) return;
    const offer = this.#queue.shift();
    if (offer === undefined) return;
    this.#set({ reading: offer.name });
    const answer = await this.#bridge.review({ offer: offer.id });
    if (answer.ok && this.#state.question !== null) {
      // Another question came up meanwhile. This file is next after it.
      this.#queue.unshift(offer);
      this.#set({ reading: null });
      return;
    }
    if (answer.ok) {
      this.#set({ reading: null, question: { kind: "install", offer, review: answer.value } });
      return;
    }
    this.#set({ reading: null });
    void this.#bridge.forgetFile(offer.id);
    this.#fail(`${offer.name} was not installed. Nothing changed.`, answer.problem);
    await this.#reviewNext();
  }

  /** Review an installed theme before it becomes the active one. */
  async askUse(theme: InstalledTheme): Promise<void> {
    const answer = await this.#bridge.review({ digest: theme.digest });
    // The user has moved on to another question; that one stays.
    if (this.#state.question !== null) return;
    if (answer.ok) this.#set({ question: { kind: "use", review: answer.value }, notice: null });
    else this.#fail(`${theme.id} cannot be used.`, answer.problem);
  }

  askRemove(theme: InstalledTheme): void {
    if (this.#state.question !== null) return;
    this.#set({ question: { kind: "remove", theme }, notice: null });
  }

  /** Close the question without doing anything. */
  dismiss(): void {
    const { question } = this.#state;
    // The import being carried out still needs its file.
    if (question?.kind === "install" && question !== this.#answering) void this.#bridge.forgetFile(question.offer.id);
    this.#set({ question: null });
    void this.#reviewNext();
  }

  /** Yes to the open question. `fallback`: also remove a theme that is used. */
  async confirm(fallback = false): Promise<void> {
    const question = this.#state.question;
    if (question === null) return;
    this.#answering = question;
    if (question.kind === "install") {
      const { offer, review } = question;
      await this.#act(this.#bridge.importTheme(offer.id, review.digest), `${offer.name} was not installed. Nothing changed.`, (reply) =>
        reply.already_installed
          ? `${review.name} ${review.version} was installed already.`
          : `${review.name} ${review.version} is installed. It is not in use until you choose it.`,
      );
    } else if (question.kind === "use") {
      const { review } = question;
      await this.#act(this.#bridge.activateTheme(review.digest), `${review.name} is not in use. The theme before it stays.`, (reply) =>
        [`${review.name} ${review.version} is in use in the profile ${reply.active.profile_id}.`, ...(reply.warnings ?? [])].join(" "),
      );
    } else {
      const { theme } = question;
      await this.#act(this.#bridge.removeTheme(theme.digest, fallback), `${theme.id} was not removed.`, (reply) =>
        [
          `${theme.id} ${theme.version} is removed.`,
          ...(reply.moved_profiles?.length ? [movedText(reply.moved_profiles)] : []),
          ...(reply.warnings ?? []),
        ].join(" "),
      );
    }
    this.#answering = null;
    // Closed by the user meanwhile: what is open now is another question.
    if (this.#state.question === question) this.dismiss();
    else if (question.kind === "install") void this.#bridge.forgetFile(question.offer.id);
  }

  async pin(theme: InstalledTheme, pinned: boolean): Promise<void> {
    await this.#act(this.#bridge.pinTheme(theme.digest, pinned), `${theme.id} was not ${pinned ? "pinned" : "unpinned"}.`, () =>
      pinned ? `${theme.id} ${theme.version} is pinned. It cannot be removed.` : `${theme.id} ${theme.version} is not pinned any more.`,
    );
  }

  async exportTheme(theme: InstalledTheme): Promise<void> {
    await this.#act(this.#bridge.exportTheme(theme.digest), `${theme.id} was not exported.`, (reply) => `Exported to ${reply.path}`);
  }

  async #act<T>(action: Promise<Result<T>>, failed: string, done: (value: T) => string): Promise<void> {
    const answer = await action;
    // The list first: a notice next to the old list invites a question about
    // a theme that is not as it looks (a pinned one that seems removable).
    await this.load();
    if (answer.ok) this.#set({ notice: { kind: "done", text: done(answer.value) } });
    else this.#fail(failed, answer.problem);
  }

  #fail(text: string, problem: Problem): void {
    this.#set({ notice: { kind: "failed", text, problem } });
  }
}
