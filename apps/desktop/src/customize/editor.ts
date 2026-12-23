// What the profile editor knows and does (MGR-007, MGR-008), without React: a
// draft of the profile, what the core says the draft would give, and the way
// back for every change. Nothing is stored before the user applies the draft,
// and no theme comes into use with it that the user did not review.

import type { Bridge, Problem, ProfileInspection, SystemReport, ThemeReview } from "../ipc.ts";
import { type Notice, Store } from "../store.ts";
import { EVERYWHERE, type ProfileDocument, type Scope, sameDocument } from "./document.ts";

export type EditorQuestion =
  | { kind: "base" }
  | { kind: "surface"; surface: string }
  | { kind: "review"; reviews: ThemeReview[] }
  | { kind: "leave" };

export interface EditorState {
  /** The profile as it is stored; null before the first answer. */
  stored: ProfileInspection | null;
  document: ProfileDocument | null;
  /** What the draft gives. The answer before stays while the core works on it. */
  shown: ProfileInspection | null;
  /** Why the profile could not be read, or what is wrong with the draft. */
  problem: Problem | null;
  checking: boolean;
  /** The drafts before, the last one last. */
  past: ProfileDocument[];
  /** The monitors, when the system tells. */
  system: SystemReport | null;
  /** What the layout part shows. */
  scope: Scope;
  selected: string | null;
  question: EditorQuestion | null;
  notice: Notice | null;
}

const EMPTY: EditorState = {
  stored: null,
  document: null,
  shown: null,
  problem: null,
  checking: false,
  past: [],
  system: null,
  scope: EVERYWHERE,
  selected: null,
  question: null,
  notice: null,
};

/** As many changes as can be taken back. */
const REMEMBERED = 100;

export function isChanged({ stored, document }: EditorState): boolean {
  return stored !== null && document !== null && !sameDocument(stored.document, document);
}

/** Why the draft cannot be applied now, or null. */
export function applyObstacle(state: EditorState): string | null {
  if (!isChanged(state)) return "Nothing is changed yet.";
  if (state.checking) return "The core is looking at your change.";
  return state.problem === null ? null : "The core does not accept this change.";
}

export class EditorModel extends Store<EditorState> {
  readonly profile: string;
  #bridge: Bridge;
  #turn = 0;

  constructor(bridge: Bridge, profile: string, initial: Partial<EditorState> = {}) {
    super({ ...EMPTY, ...initial });
    this.#bridge = bridge;
    this.profile = profile;
  }

  /** Read the profile as it is stored. A draft is lost with it. */
  async open(): Promise<void> {
    this.#turn += 1;
    const turn = this.#turn;
    const [answer, system] = await Promise.all([this.#bridge.inspectProfile(this.profile), this.#bridge.systemReport()]);
    if (turn !== this.#turn) return;
    this.set({
      ...(answer.ok ? { stored: answer.value, shown: answer.value, document: answer.value.document, past: [], problem: null } : { problem: answer.problem }),
      ...(system.ok ? { system: system.value } : {}),
      checking: false,
    });
  }

  /** Change the draft and ask what it gives then. */
  async change(edit: (document: ProfileDocument) => ProfileDocument): Promise<void> {
    const { document, past } = this.snapshot();
    if (document === null) return;
    const next = edit(document);
    if (sameDocument(next, document)) return;
    await this.#draft(next, [...past, document].slice(-REMEMBERED));
  }

  async undo(): Promise<void> {
    const { past } = this.snapshot();
    const last = past.at(-1);
    if (last !== undefined) await this.#draft(last, past.slice(0, -1));
  }

  /** The profile as it is stored, which can be undone too. */
  async reset(): Promise<void> {
    const { stored } = this.snapshot();
    if (stored !== null) await this.change(() => stored.document);
  }

  show(part: Partial<Pick<EditorState, "scope" | "selected">>): void {
    this.set(part);
  }

  ask(question: EditorQuestion): void {
    this.set({ question, notice: null });
  }

  dismiss(): void {
    this.set({ question: null });
  }

  /** Apply the draft, after the reviews of what comes into use with it. */
  async apply(): Promise<void> {
    if (applyObstacle(this.snapshot()) !== null) return;
    this.note(null);
    const { stored, shown } = this.snapshot();
    const reviews: ThemeReview[] = [];
    // Nothing of a profile that is not in use is shown; using it asks.
    if (stored?.profile.active) {
      const known = new Set(stored.profile.locked.map(({ digest }) => digest));
      for (const { digest } of shown?.profile.locked ?? []) {
        if (known.has(digest)) continue;
        const review = await this.#bridge.review({ digest });
        if (!review.ok) return this.#failed(review.problem);
        reviews.push(review.value);
      }
    }
    if (reviews.length > 0) this.ask({ kind: "review", reviews });
    else await this.save();
  }

  /** Store the draft; the core applies the profile in use as one step. */
  async save(): Promise<void> {
    const { stored, document, question } = this.snapshot();
    if (stored === null || document === null) return;
    const answer = await this.#bridge.saveProfile(stored.profile.revision, document);
    if (this.snapshot().question === question) this.dismiss();
    if (!answer.ok) return this.#failed(answer.problem);
    await this.open();
    const { profile, warnings } = answer.value;
    this.note({ kind: "done", text: [`${profile.id} is saved${profile.active ? " and in use as you see it here" : ""}.`, ...(warnings ?? [])].join(" ") });
  }

  #failed(problem: Problem): void {
    this.note({ kind: "failed", text: `${this.profile} was not changed. Your draft is still here.`, problem });
  }

  async #draft(document: ProfileDocument, past: ProfileDocument[]): Promise<void> {
    this.#turn += 1;
    const turn = this.#turn;
    this.set({ document, past, checking: true, notice: null });
    const answer = await this.#bridge.inspectProfile(this.profile, document);
    if (turn !== this.#turn) return; // changed again meanwhile
    this.set({ checking: false, ...(answer.ok ? { shown: answer.value, problem: null } : { problem: answer.problem }) });
  }
}
