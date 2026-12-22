// What the Customize page knows and does (PRF-004), without React: the
// stored profiles, the installed themes with the surfaces they have, the
// question that is open and what came of the last change. The core stores,
// locks and applies; the lists are read again after every change.

import type { ActivationReply, Bridge, InstalledTheme, Problem, Profile, ProfileChange, Result } from "../ipc.ts";
import { surfaceName } from "../integrations/words.ts";
import { type Notice, Store } from "../store.ts";

/** An installed theme that can lend its surfaces. */
export interface Lender {
  digest: string;
  id: string;
  version: string;
  name: string;
  surfaces: string[];
}

export type CustomizeQuestion = { kind: "surface"; profile: Profile; surface: string } | { kind: "create" };

export interface CustomizeState {
  /** Null before the first answer. */
  profiles: Profile[] | null;
  lenders: Lender[];
  /** Why the profiles could not be read just now. */
  problem: Problem | null;
  question: CustomizeQuestion | null;
  notice: Notice | null;
}

const EMPTY: CustomizeState = { profiles: null, lenders: [], problem: null, question: null, notice: null };

export class CustomizeModel extends Store<CustomizeState> {
  #bridge: Bridge;
  /** What a release has never changes, so each is asked for once. */
  #known = new Map<string, Lender>();
  #loading = 0;

  constructor(bridge: Bridge, initial: Partial<CustomizeState> = {}) {
    super({ ...EMPTY, ...initial });
    this.#bridge = bridge;
  }

  async load(): Promise<void> {
    this.#loading += 1;
    const turn = this.#loading;
    const [profiles, themes] = await Promise.all([this.#bridge.profiles(), this.#bridge.themes()]);
    const lenders = themes.ok ? await this.#lenders(themes.value.packages) : null;
    if (turn !== this.#loading) return; // a newer question is on its way
    this.set({
      ...(profiles.ok ? { profiles: profiles.value.profiles, problem: null } : { problem: profiles.problem }),
      ...(lenders ? { lenders } : {}),
    });
  }

  async #lenders(packages: InstalledTheme[]): Promise<Lender[]> {
    const lenders: Lender[] = [];
    for (const { digest, id, version } of packages) {
      const known = this.#known.get(digest);
      if (known) {
        lenders.push(known);
        continue;
      }
      const review = await this.#bridge.review({ digest });
      // A theme that cannot be read cannot lend anything.
      if (!review.ok) continue;
      const lender = { digest, id, version, name: review.value.name, surfaces: review.value.surfaces ?? [] };
      this.#known.set(digest, lender);
      lenders.push(lender);
    }
    return lenders;
  }

  ask(question: CustomizeQuestion): void {
    this.set({ question, notice: null });
  }

  dismiss(): void {
    this.set({ question: null });
  }

  async create(id: string, theme: string): Promise<void> {
    await this.#change(this.#bridge.createProfile(id, theme), `${id || "The profile"} was not created.`, ({ profile }) => `${profile.id} is created. It is not in use until you choose it.`);
  }

  /** `theme`: a digest, or null for the profile's own theme. */
  async setSurface(profile: Profile, surface: string, theme: string | null): Promise<void> {
    const name = surfaceName(surface);
    await this.#change(this.#bridge.setSurface(profile.id, surface, theme), `${name} of ${profile.id} was not changed.`, ({ profile: now }) => {
      const from = now.surfaces[surface];
      return `${name} of ${now.id} comes from ${from ? `${from.id} ${from.version}` : "the profile's own theme"} now.`;
    });
  }

  async use(profile: Profile): Promise<void> {
    await this.#change(this.#bridge.activateProfile(profile.id), `${profile.id} is not in use. The profile before it stays.`, () => `${profile.id} is in use.`);
  }

  async #change<T extends ProfileChange | ActivationReply>(action: Promise<Result<T>>, failed: string, done: (value: T) => string): Promise<void> {
    const { question } = this.snapshot();
    const answer = await action;
    // First the lists, so that nothing on the page contradicts the notice.
    await this.load();
    this.report(answer, failed, (value) => [done(value), ...(value.warnings ?? [])].join(" "));
    if (question !== null && this.snapshot().question === question) this.dismiss();
  }
}
