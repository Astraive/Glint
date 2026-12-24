// What the Discover page knows and does (MGR-005), without React. The lists
// come from this computer first, then from the registries; one that does not
// answer keeps its last list. A theme that the user picks becomes a file on
// offer, so its review and its installation are the Installed page's.

import { claimed, claimedAddress } from "../claimed.ts";
import type { Bridge, Discovered, InstalledTheme, Offer, Problem, SourceFound } from "../ipc.ts";
import { type Notice, Store } from "../store.ts";
import { type GalleryEntry, registryName } from "./words.ts";

/** The question about an address of the user's own (MGR-006): first which, then what is there. */
export interface SourceQuestion {
  address: string;
  /** What is there; null while the address is being typed. */
  found: SourceFound | null;
  /** What a new registry will be called on this computer. */
  name: string;
  /** Why the last answer came to nothing. */
  problem: Problem | null;
}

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
  source: SourceQuestion | null;
  notice: Notice | null;
}

const EMPTY: DiscoverState = { discovered: null, problem: null, core: null, looking: false, installed: [], query: "", source: null, notice: null };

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
    const name = claimed(theme.name);
    const offer = await this.#bridge.discoverGet(registry.name, theme.id, theme.version);
    if (offer.ok) this.#onOffer({ ...offer.value, name: `${name} ${theme.version}` });
    else this.note({ kind: "failed", text: `${name} was not downloaded. Nothing changed.`, problem: offer.problem });
  }

  askSource(): void {
    this.set({ source: { address: "", found: null, name: "", problem: null }, notice: null });
  }

  /** What the user types into the question. */
  typeSource(change: Partial<Pick<SourceQuestion, "address" | "name">>): void {
    const { source } = this.snapshot();
    if (source !== null) this.set({ source: { ...source, ...change } });
  }

  dismissSource(): void {
    this.set({ source: null });
  }

  /** Ask the server what is at the address. Nothing is downloaded yet. */
  async lookAtSource(): Promise<void> {
    const asked = this.snapshot().source;
    if (asked === null) return;
    const answer = await this.#bridge.lookAtSource(asked.address);
    this.#answerSource(asked, answer.ok ? { found: answer.value, name: registryName(answer.value.address), problem: null } : { problem: answer.problem });
  }

  /** Download the theme there and hand it over for its review, or add the registry. */
  async takeSource(): Promise<void> {
    const asked = this.snapshot().source;
    if (asked === null || asked.found === null) return;
    const { kind, address } = asked.found;
    if (kind === "theme") {
      const offer = await this.#bridge.getSource(address);
      if (!offer.ok) {
        this.#answerSource(asked, { problem: offer.problem });
      } else if (this.snapshot().source === null) {
        // Closed meanwhile: the user does not want it any more.
        void this.#bridge.forgetFile(offer.value.id);
      } else {
        this.dismissSource();
        this.#onOffer({ ...offer.value, name: claimedAddress(address) });
      }
      return;
    }
    const added = await this.#bridge.addRegistry(asked.name, address);
    if (!added.ok) {
      this.#answerSource(asked, { problem: added.problem });
      return;
    }
    this.dismissSource();
    this.note({ kind: "done", text: `The registry ${asked.name} is added. Nobody but its owner checks what it lists.` });
    await this.#ask("current", this.#start());
  }

  /** Unless the user closed or changed the question meanwhile. */
  #answerSource(asked: SourceQuestion, change: Partial<SourceQuestion>): void {
    if (this.snapshot().source === asked) this.set({ source: { ...asked, ...change } });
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
