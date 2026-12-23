// What the Discover page knows and does (MGR-005), without React. The lists
// come from this computer first, then from the registries; one that does not
// answer keeps its last list. A theme that the user picks becomes a file on
// offer, so its review and its installation are the Installed page's.

import type { Bridge, Discovered, InstalledTheme, Offer, Problem } from "../ipc.ts";
import { type Notice, Store } from "../store.ts";
import type { GalleryEntry } from "./words.ts";

export interface DiscoverState {
  /** Null before the first answer. */
  discovered: Discovered | null;
  /** Why the registries are not known at all. */
  problem: Problem | null;
  /** Why the core does not answer, for example because it refuses this window. */
  core: Problem | null;
  /** A registry is being asked. */
  looking: boolean;
  /** Tells which themes are installed already; empty when the core does not say. */
  installed: InstalledTheme[];
  query: string;
  notice: Notice | null;
}

const EMPTY: DiscoverState = { discovered: null, problem: null, core: null, looking: false, installed: [], query: "", notice: null };

export class DiscoverModel extends Store<DiscoverState> {
  #bridge: Bridge;
  #onOffer: (offer: Offer) => void;
  #loading = 0;

  constructor(bridge: Bridge, onOffer: (offer: Offer) => void, initial: Partial<DiscoverState> = {}) {
    super({ ...EMPTY, ...initial });
    this.#bridge = bridge;
    this.#onOffer = onOffer;
  }

  /** The lists on this computer at once, then the ones that are out of date. */
  async load(): Promise<void> {
    const turn = this.#start();
    const [cached, themes] = await Promise.all([this.#bridge.discover("cached"), this.#bridge.themes()]);
    if (turn !== this.#loading) return; // a newer question is on its way
    this.set({
      ...(cached.ok ? { discovered: cached.value, problem: null } : { problem: cached.problem }),
      installed: themes.ok ? themes.value.packages : [],
      core: themes.ok ? null : themes.problem,
    });
    await this.#ask("current", turn);
  }

  /** Ask every registry now. */
  async refresh(): Promise<void> {
    this.note(null);
    await this.#ask("refresh", this.#start());
  }

  search(query: string): void {
    this.set({ query });
  }

  /** Download a theme and hand it over for its review. */
  async get({ registry, theme }: GalleryEntry): Promise<void> {
    this.note(null);
    const offer = await this.#bridge.discoverGet(registry.name, theme.id, theme.version);
    if (offer.ok) this.#onOffer({ ...offer.value, name: `${theme.name} ${theme.version}` });
    else this.note({ kind: "failed", text: `${theme.name} was not downloaded. Nothing changed.`, problem: offer.problem });
  }

  #start(): number {
    this.#loading += 1;
    this.set({ looking: true });
    return this.#loading;
  }

  async #ask(mode: "current" | "refresh", turn: number): Promise<void> {
    const answer = await this.#bridge.discover(mode);
    if (turn !== this.#loading) return;
    this.set({ looking: false, ...(answer.ok ? { discovered: answer.value, problem: null } : { problem: answer.problem }) });
  }
}
