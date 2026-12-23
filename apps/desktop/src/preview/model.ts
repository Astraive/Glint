// What the Preview page knows and does (MGR-003), without React: which
// installed themes are shown on which simulated platform, what the preview says
// about them, and the two ways back for the real desktop. The preview itself
// runs beside the page (glint-preview), in a window that can call nothing here.

import type { Bridge, InstalledTheme, Offer, PreviewState, Problem } from "../ipc.ts";
import { type Notice, Store } from "../store.ts";

export type PreviewQuestion = "theme" | "compare" | "platform" | "revert" | "safe-mode";

export interface PreviewPageState {
  /** Null before the first answer of the core. */
  themes: InstalledTheme[] | null;
  /** The theme that is shown and the one beside it, by digest. */
  theme: string | null;
  other: string | null;
  /** The update that stands beside it instead, before it is installed (MGR-006). */
  offer: Offer | null;
  platform: string;
  /** What the preview shows now; null while it opens. */
  shown: PreviewState | null;
  /** Why there is no preview. */
  problem: Problem | null;
  question: PreviewQuestion | null;
  notice: Notice | null;
}

const EMPTY: PreviewPageState = {
  themes: null,
  theme: null,
  other: null,
  offer: null,
  platform: "windows",
  shown: null,
  problem: null,
  question: null,
  notice: null,
};

export class PreviewModel extends Store<PreviewPageState> {
  #bridge: Bridge;
  /** One request to the preview at a time, in order. */
  #last: Promise<unknown> = Promise.resolve();

  constructor(bridge: Bridge, initial: Partial<PreviewPageState> = {}) {
    super({ ...EMPTY, ...initial });
    this.#bridge = bridge;
  }

  #next<T>(work: () => Promise<T>): Promise<T> {
    const done = this.#last.then(work);
    this.#last = done;
    return done;
  }

  /** Show the theme in use, or the one that was chosen before. */
  async start(): Promise<void> {
    const answer = await this.#bridge.themes();
    if (!answer.ok) {
      this.set({ problem: answer.problem });
      return;
    }
    const { packages, active } = answer.value;
    const known = (digest: string | null) => packages.find((theme) => theme.digest === digest)?.digest ?? null;
    const { theme, other } = this.snapshot();
    this.set({ themes: packages, theme: known(theme) ?? known(active?.digest ?? null) ?? packages[0]?.digest ?? null, other: known(other) });
    await this.#open();
  }

  #open(): Promise<void> {
    this.set({ shown: null, problem: null });
    return this.#next(async () => {
      const { theme, other, offer, platform } = this.snapshot();
      if (theme === null) return;
      const answer = await this.#bridge.openPreview(offer !== null || other === null ? [theme] : [theme, other], platform, offer?.id);
      this.set(answer.ok ? { shown: answer.value } : { problem: answer.problem });
    });
  }

  /** Ask the preview again: a surface may be hidden, refused or gone by now. */
  async refresh(): Promise<void> {
    const before = this.snapshot().shown;
    if (before === null) return;
    const answer = await this.#next(() => this.#bridge.previewState());
    // Another one is being opened.
    if (this.snapshot().shown !== before) return;
    if (answer.ok && answer.value !== null && JSON.stringify(answer.value) !== JSON.stringify(before)) this.set({ shown: answer.value });
  }

  close(): Promise<unknown> {
    return this.#next(() => this.#bridge.closePreview());
  }

  async choose(change: Partial<Pick<PreviewPageState, "theme" | "other" | "platform">>): Promise<void> {
    // Another theme ends the comparison with an update.
    const offer = change.platform === undefined ? null : this.snapshot().offer;
    this.set({ ...change, offer, question: null, notice: null });
    await this.#open();
  }

  async toggle(surface: string): Promise<void> {
    await this.#next(() => this.#bridge.togglePreview(surface));
    await this.refresh();
  }

  ask(question: PreviewQuestion): void {
    this.set({ question, notice: null });
  }

  dismiss(): void {
    this.set({ question: null });
  }

  /** The desktop, not the preview: the theme before, or safe mode. */
  async recover(question: "revert" | "safe-mode"): Promise<void> {
    if (question === "revert") {
      this.report(await this.#bridge.revertTheme(), "The theme before is not back. Nothing changed.", ({ package: theme, active, warnings }) =>
        [`${theme.id} ${theme.version} is in use again in the profile ${active.profile_id}.`, ...(warnings ?? [])].join(" "),
      );
    } else {
      this.report(await this.#bridge.safeMode(), "Safe mode is not on. Nothing changed.", ({ package: theme, warnings }) =>
        [`Safe mode is on, with ${theme.id} ${theme.version}. Your profiles keep their themes.`, ...(warnings ?? [])].join(" "),
      );
    }
    if (this.snapshot().question === question) this.dismiss();
  }
}
