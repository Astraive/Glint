// What the Settings page does (MGR-009), without React: stop the core, enter
// safe mode, undo an interrupted change and save a report. Each one asks
// first or writes a new file, and says what came of it.

import type { Bridge } from "../ipc.ts";
import { type Notice, Store } from "../store.ts";

export type SettingsQuestion = "stop" | "safe-mode" | "recover";

export interface SettingsState {
  question: SettingsQuestion | null;
  notice: Notice | null;
}

export class SettingsModel extends Store<SettingsState> {
  #bridge: Bridge;

  constructor(bridge: Bridge, initial: Partial<SettingsState> = {}) {
    super({ question: null, notice: null, ...initial });
    this.#bridge = bridge;
  }

  ask(question: SettingsQuestion): void {
    this.set({ question, notice: null });
  }

  dismiss(): void {
    this.set({ question: null });
  }

  async confirm(): Promise<void> {
    const { question } = this.snapshot();
    if (question === null) return;
    if (question === "stop") {
      this.report(await this.#bridge.stopCore(), "Glint was not stopped.", () => "Glint is stopping. Start glint-daemon to have it back.");
    } else if (question === "safe-mode") {
      this.report(await this.#bridge.safeMode(), "Safe mode is not on. Nothing changed.", ({ package: theme, warnings }) =>
        [`Safe mode is on, with ${theme.id} ${theme.version}. Your profiles keep their themes.`, ...(warnings ?? [])].join(" "),
      );
    } else {
      const answer = await this.#bridge.recover();
      const partly = !answer.ok && answer.problem.failure === "rollback-incomplete";
      this.report(answer, partly ? "Not everything could be put back." : "The interrupted change was not undone.", ({ recovered, restored }) =>
        !recovered
          ? "There was nothing to undo."
          : restored.length === 0
            ? "The interrupted change is undone. It had changed no system setting."
            : `The interrupted change is undone. Put back: ${restored.join(", ")}.`,
      );
    }
    if (this.snapshot().question === question) this.dismiss();
  }

  async saveReport(): Promise<void> {
    this.report(await this.#bridge.saveReport(), "The report was not saved.", ({ path }) => `Saved to ${path}. Look through it before you share it.`);
  }
}
