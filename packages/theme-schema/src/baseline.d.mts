export type Support = "supported" | "unsupported" | "not-measured";

export interface BaselineFeature {
  readonly id: string;
  readonly language: "css" | "js";
  readonly kind: string;
  readonly match: string;
  readonly webview2: string;
  readonly portable?: boolean;
  readonly note?: string;
}

export interface BaselineWarning {
  readonly code: "GLINT_BASELINE";
  readonly file: string;
  readonly line: number;
  readonly feature: string;
  /** The engines that lack the feature, or in which nobody measured it. */
  readonly engines: readonly string[];
  readonly message: string;
}

export declare const BASELINE: {
  readonly measured: string;
  readonly engines: Readonly<
    Record<
      "webview2" | "webkitgtk" | "wkwebview",
      { readonly name: string; readonly system: string; readonly status: string }
    >
  >;
  readonly features: readonly BaselineFeature[];
};

export declare function lintBaseline(
  text: string,
  options: { readonly file: string; readonly language: "css" | "js" },
): BaselineWarning[];
