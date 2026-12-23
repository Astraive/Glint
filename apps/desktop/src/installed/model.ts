// What the Installed page knows and does, without React: the list the core
// reports, the files waiting for a review, the question being asked and what
// came of the last action. Every action goes to the core over the bridge, the
// same operations `glint theme` uses, and the list is read again afterwards,
// so the page never shows a change that did not happen.

import type { Bridge, FileEvent, InstalledTheme, Offer, Problem, Result, ThemeList, ThemeReview } from "../ipc.ts";
import { invalidPackageFacts, isInvalidPackage } from "../states.ts";
import { type Notice, reportNotice, Store } from "../store.ts";
import { movedText } from "./words.ts";

/** The question a dialog asks before anything changes. */
export type Question =
  | { kind: "install"; offer: Offer; review: ThemeReview }
  | { kind: "use"; review: ThemeReview }
  | { kind: "remove"; theme: InstalledTheme };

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

export class InstalledModel extends Store<InstalledState> {
  #bridge: Bridge;
  #queue: Offer[] = [];
  /** The question whose answer is being carried out. */
  #answering: Question | null = null;
  #loading = 0;

  constructor(bridge: Bridge, initial: Partial<InstalledState> = {}) {
    super({ ...EMPTY, ...initial });
    this.#bridge = bridge;
  }

  /** Read the list from the core. What was last known stays when it fails. */
  async load(): Promise<void> {
    this.#loading += 1;
    const turn = this.#loading;
    const answer = await this.#bridge.themes();
    if (turn !== this.#loading) return; // a newer question is on its way
    this.set(answer.ok ? { list: answer.value, problem: null } : { problem: answer.problem });
  }

  /** Files dragged over, dropped on or opened with the window. */
  onFiles(event: FileEvent): void {
    this.set({ dragging: event.kind === "over" });
    if (event.kind === "offered") {
      this.set({ notice: null });
      this.#queue.push(...event.files);
      void this.#reviewNext();
    }
  }

  /** A file chosen in the page's own dialog. */
  async choose(file: { name: string; arrayBuffer(): Promise<ArrayBuffer> }): Promise<void> {
    this.set({ notice: null });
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
    if (this.snapshot().question !== null || this.snapshot().reading !== null) return;
    const offer = this.#queue.shift();
    if (offer === undefined) return;
    this.set({ reading: offer.name });
    const answer = await this.#bridge.review({ offer: offer.id });
    if (answer.ok && this.snapshot().question !== null) {
      // Another question came up meanwhile. This file is next after it.
      this.#queue.unshift(offer);
      this.set({ reading: null });
      return;
    }
    if (answer.ok) {
      this.set({ reading: null, question: { kind: "install", offer, review: answer.value } });
      return;
    }
    this.set({ reading: null });
    void this.#bridge.forgetFile(offer.id);
    this.#fail(`${offer.name} was not installed. Nothing changed.`, answer.problem);
    if (isInvalidPackage(answer.problem)) void this.#lookAfter(answer.problem);
    await this.#reviewNext();
  }

  /** Review an installed theme before it becomes the active one. */
  async askUse(theme: InstalledTheme): Promise<void> {
    const answer = await this.#bridge.review({ digest: theme.digest });
    // The user has moved on to another question; that one stays.
    if (this.snapshot().question !== null) return;
    if (answer.ok) this.set({ question: { kind: "use", review: answer.value }, notice: null });
    else this.#fail(`${theme.id} cannot be used.`, answer.problem);
  }

  askRemove(theme: InstalledTheme): void {
    if (this.snapshot().question !== null) return;
    this.set({ question: { kind: "remove", theme }, notice: null });
  }

  /** Close the question without doing anything. */
  dismiss(): void {
    const { question } = this.snapshot();
    // The import being carried out still needs its file.
    if (question?.kind === "install" && question !== this.#answering) void this.#bridge.forgetFile(question.offer.id);
    this.set({ question: null });
    void this.#reviewNext();
  }

  /** Yes to the open question. `fallback`: also remove a theme that is used. */
  async confirm(fallback = false): Promise<void> {
    const question = this.snapshot().question;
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
    if (this.snapshot().question === question) this.dismiss();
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
    // First the list, so that nothing on the page contradicts the notice.
    await this.load();
    this.report(answer, failed, done);
  }

  /** Write the redacted diagnostics to the downloads folder. */
  async saveReport(): Promise<void> {
    this.note(reportNotice(await this.#bridge.saveReport()));
  }

  /** Add what is still as it was to the notice about an invalid package. */
  async #lookAfter(problem: Problem): Promise<void> {
    const system = await this.#bridge.systemReport();
    if (this.snapshot().list === null) await this.load();
    const { notice, list } = this.snapshot();
    // Something else has happened since; that stays.
    if (notice?.kind !== "failed" || notice.problem !== problem) return;
    this.note({ ...notice, facts: invalidPackageFacts(list, system.ok ? system.value : null) });
  }

  #fail(text: string, problem: Problem): void {
    this.note({ kind: "failed", text, problem });
  }
}
