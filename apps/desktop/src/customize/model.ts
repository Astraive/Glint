// What the Customize page knows and does (PRF-004), without React: the
// stored profiles, the installed themes with the surfaces they have, the
// question that is open and what came of the last change. The core stores,
// locks and applies; the lists are read again after every change. No theme
// comes into use here before the user saw its review (MGR-004), the same one
// the Installed page shows.

import type { ActivationReply, Bridge, InstalledTheme, Problem, Profile, ProfileChange, ProfileTheme, Result, ThemeReview } from "../ipc.ts";
import { surfaceName } from "../integrations/words.ts";
import { type Notice, Store } from "../store.ts";
import { EditorModel } from "./editor.ts";

/** An installed theme that can lend its surfaces. */
export interface Lender {
  digest: string;
  id: string;
  version: string;
  name: string;
  surfaces: string[];
}

/** What the user chose: use a profile, or change one surface of it. */
export interface Plan {
  profile: string;
  /** `theme`: a digest, or null for the profile's own theme. */
  change: { surface: string; theme: string | null } | null;
}

export type CustomizeQuestion =
  | { kind: "surface"; profile: Profile; surface: string }
  | { kind: "create" }
  /** `again`: the themes changed while the user was reading. */
  | { kind: "review"; plan: Plan; reviews: ThemeReview[]; again: boolean };

export interface CustomizeState {
  /** Null before the first answer. */
  profiles: Profile[] | null;
  lenders: Lender[];
  /** Why the profiles or the themes could not be read just now. */
  problem: Problem | null;
  question: CustomizeQuestion | null;
  notice: Notice | null;
  /** The profile that is edited, with its draft, in place of the list. */
  editor: EditorModel | null;
}

const EMPTY: CustomizeState = { profiles: null, lenders: [], problem: null, question: null, notice: null, editor: null };

export class CustomizeModel extends Store<CustomizeState> {
  #bridge: Bridge;
  /** What a release has never changes, so each is asked for once. */
  #known = new Map<string, Lender>();
  #packages: InstalledTheme[] = [];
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
    if (themes.ok) this.#packages = themes.value.packages;
    this.set({
      ...(profiles.ok ? { profiles: profiles.value.profiles } : {}),
      ...(lenders ? { lenders } : {}),
      problem: !profiles.ok ? profiles.problem : themes.ok ? null : themes.problem,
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

  /** Edit a profile. The draft stays here while the user is on other pages. */
  edit(profile: string): void {
    this.set({ editor: new EditorModel(this.#bridge, profile), notice: null });
  }

  /** Back to the list; a draft is gone with it. */
  async leave(): Promise<void> {
    this.set({ editor: null });
    await this.load();
  }

  async create(id: string, theme: string): Promise<void> {
    await this.#change(this.#bridge.createProfile(id, theme), `${id || "The profile"} was not created.`, ({ profile }) => `${profile.id} is created. It is not in use until you choose it.`);
  }

  /** `theme`: a digest, or null for the profile's own theme. */
  async setSurface(profile: Profile, surface: string, theme: string | null): Promise<void> {
    await this.#carryOut({ profile: profile.id, change: { surface, theme } }, null);
  }

  async use(profile: Profile): Promise<void> {
    this.set({ notice: null });
    await this.#carryOut({ profile: profile.id, change: null }, null);
  }

  /** Yes to the reviews that are open. */
  async confirm(): Promise<void> {
    const { question } = this.snapshot();
    if (question?.kind === "review") await this.#carryOut(question.plan, question.reviews);
  }

  /**
   * Do what `plan` says, unless it brings a theme into use that is not in
   * `reviewed`: then ask with the reviews first. The profile may have changed
   * since the page showed it, so it is read again just before.
   */
  async #carryOut(plan: Plan, reviewed: ThemeReview[] | null): Promise<void> {
    const { question } = this.snapshot();
    const { change } = plan;
    const failed = change ? `${surfaceName(change.surface)} of ${plan.profile} was not changed.` : `${plan.profile} is not in use. The profile before it stays.`;
    const arriving = await this.#arriving(plan);
    // Closed meanwhile, or the user has moved on to another question.
    if (this.snapshot().question !== question) return;
    if (!arriving.ok) {
      this.note({ kind: "failed", text: failed, problem: arriving.problem });
      this.dismiss();
      return;
    }
    if (arriving.value.some(({ digest }) => !reviewed?.some((seen) => seen.digest === digest))) {
      this.set({ question: { kind: "review", plan, reviews: arriving.value, again: reviewed !== null } });
      return;
    }
    if (change === null) {
      await this.#change(this.#bridge.activateProfile(plan.profile), failed, () => `${plan.profile} is in use.`);
      return;
    }
    await this.#change(this.#bridge.setSurface(plan.profile, change.surface, change.theme), failed, ({ profile: now }) => {
      const from = now.surfaces[change.surface];
      return `${surfaceName(change.surface)} of ${now.id} comes from ${from ? `${from.id} ${from.version}` : "the profile's own theme"} now.`;
    });
  }

  /** The review of every theme that `plan` brings into use and that is not in use now. */
  async #arriving({ profile: id, change }: Plan): Promise<Result<ThemeReview[]>> {
    await this.load();
    const { profiles, problem } = this.snapshot();
    if (problem !== null) return { ok: false, problem };
    const profile = profiles?.find((entry) => entry.id === id);
    if (profile === undefined) return missing("GLINT_INSTALL_PROFILE_NOT_FOUND", `There is no profile ${id} any more.`);
    // Nothing of a profile that is not in use is shown; using it asks.
    if (change !== null && !profile.active) return { ok: true, value: [] };

    const { [change?.surface ?? ""]: _, ...others } = profile.surfaces;
    const themes: (ProfileTheme | null)[] = [profile.base_theme, ...Object.values(others)];
    if (change !== null && change.theme !== null) {
      const chosen = this.#packages.find(({ digest }) => digest === change.theme);
      if (chosen === undefined) return missing("GLINT_INSTALL_NOT_INSTALLED", "The theme you chose is not installed any more.");
      themes.push(chosen);
    }

    const active = profiles?.find((entry) => entry.active);
    const seen = new Set(active?.locked.map(({ digest }) => digest));
    const reviews: ThemeReview[] = [];
    for (const theme of themes) {
      if (theme === null) continue; // the default theme is a part of Glint
      const releases = this.#packages.filter((entry) => entry.id === theme.id && entry.version === theme.version);
      if (releases.length === 0) return missing("GLINT_INSTALL_NOT_INSTALLED", `${theme.id} ${theme.version} is not installed.`);
      for (const { digest } of releases) {
        if (seen.has(digest)) continue;
        seen.add(digest);
        const review = await this.#bridge.review({ digest });
        if (!review.ok) return review;
        reviews.push(inProfile(review.value, id));
      }
    }
    return { ok: true, value: reviews };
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

function missing(code: string, message: string): Result<never> {
  return { ok: false, problem: { code, category: "failure", message } };
}

/** The core reviews for the profile in use, and a permission counts in one profile only. */
function inProfile(review: ThemeReview, profile: string): ThemeReview {
  if (review.profile_id === profile) return review;
  return { ...review, profile_id: profile, permissions: review.permissions.map((permission) => ({ ...permission, granted: false })) };
}
