// GENERATED FILE - DO NOT EDIT.
// Source: crates/glint-installer/src/failure.rs (installer error taxonomy, INS-006).
// Regenerate: GLINT_UPDATE_TYPES=1 cargo test -p glint-installer --test errors
// `cargo test` fails when this file differs from the generator output.

/** What each failed installation, activation or rollback means and what to do about it. */
export const INSTALLER_FAILURES = {
  "source-not-found": {
    exitCode: 7,
    message: "The theme or file could not be found.",
    hint: "Check the spelling and the path; `glint theme list` shows the installed themes.",
  },
  "auth-required": {
    exitCode: 9,
    message: "The theme's source asks for a sign-in.",
    hint: "Sign in to the source with your system's credential manager, then try again.",
  },
  "download-failed": {
    exitCode: 10,
    message: "The theme could not be downloaded.",
    hint: "Check the network connection and try again; installed themes keep working offline.",
  },
  "hash-mismatch": {
    exitCode: 11,
    message: "The theme's files are not the ones that were installed or published.",
    hint: "Import the theme again from a source you trust; that replaces the damaged files. `glint safe-mode` always works.",
  },
  "invalid-archive": {
    exitCode: 4,
    message: "The package is damaged or not allowed.",
    hint: "Get the package again. If it still fails, its author has to fix what the error names.",
  },
  "invalid-manifest": {
    exitCode: 12,
    message: "The theme's description (glint.json) is missing or invalid.",
    hint: "Theme authors: `glint theme validate` names the field. Otherwise, get a newer version of the theme.",
  },
  "unsupported-platform": {
    exitCode: 3,
    message: "This does not work on this system.",
    hint: "Choose a theme or source that supports this system; nothing was changed.",
  },
  "missing-capability": {
    exitCode: 13,
    message: "The theme needs something this system does not offer right now.",
    hint: "`glint doctor` lists what is available. Choose another theme or make the listed capability available, then try again.",
  },
  "permission-denied": {
    exitCode: 5,
    message: "The operating system refused access.",
    hint: "Check who may access the path or setting named above; do not run Glint as an administrator to get around it.",
  },
  "dependency-conflict": {
    exitCode: 14,
    message: "This conflicts with what is installed or in use, or needs a package that is not.",
    hint: "Switch the profiles named above to another theme, or remove the installed release first. `glint theme remove --fallback` gives them the default theme. A theme that needs another package cannot be installed without it.",
  },
  "filesystem-full": {
    exitCode: 15,
    message: "The disk is full.",
    hint: "Free some disk space and try again; nothing was changed.",
  },
  "renderer-start-failed": {
    exitCode: 16,
    message: "The theme's surfaces could not be opened.",
    hint: "Try again; `glint status` lists the surfaces and why any of them is missing.",
  },
  "native-apply-failed": {
    exitCode: 17,
    message: "A desktop setting could not be changed, so everything was put back.",
    hint: "Change the setting named above in your system's own settings to see whether it is locked, then try again.",
  },
  "rollback-incomplete": {
    exitCode: 18,
    message: "Some desktop settings may not be back to their previous values.",
    hint: "Check the settings named above in your system's own settings. If an interrupted change still waits to be undone, run `glint recover`.",
  },
} as const;

/** Stable names of the error taxonomy. */
export type InstallerFailureCode = keyof typeof INSTALLER_FAILURES;
