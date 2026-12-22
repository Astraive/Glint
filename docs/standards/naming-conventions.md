# Glint naming conventions

Glint combines Rust, native platform adapters, a TypeScript SDK, and a Tauri/React UI. Use each language’s conventions at its own boundary.

## Paths and filenames

- Use lowercase kebab-case for the repository slug (`glint`), ordinary directories (`desktop-runtime/`), and documentation files (`wallpaper-specification.md`).
- Keep conventional entry-point names such as `README.md`, `AGENTS.md`, `LICENSE`, and `Cargo.toml`. Use kebab-case for scripts and configuration filenames unless the tool requires a fixed name.
- Use slash-separated branch names with kebab-case segments, such as `codex/desktop-runtime`; follow the existing repository commit convention. Avoid paths that differ only by case.

## Rust and system code

| Entity | Convention | Example |
| --- | --- | --- |
| Rust crate | kebab-case | `glint-core` |
| Rust module, module directory, source file | snake_case | `render_engine`, `render_engine/`, `render_engine.rs` |
| Struct, enum, variant, trait, type alias, generic parameter | PascalCase | `WallpaperConfig`, `WallpaperBackend`, `T` |
| Function, method, field, variable, macro | snake_case | `apply_wallpaper()`, `active_wallpaper` |
| Constant, static, environment variable | SCREAMING_SNAKE_CASE | `MAX_RETRIES`, `GLOBAL_REGISTRY`, `GLINT_CACHE_DIR` |
| Lifetime | lowercase | `'a`, `'ctx` |
| Cargo feature and CLI flag | kebab-case | `native-backend`, `--dry-run` |
| Database table and column | snake_case | `installed_themes`, `created_at` |
| CLI subcommand and API path segment | kebab-case | `safe-mode`, `/api/desktop-runtime` |
| Event or telemetry identifier | dot.case | `glint.wallpaper.changed` |
| Namespaced resource ID | colon-separated | `glint:theme:midnight-blue` |

Cargo package names can contain hyphens; Rust imports use the underscore form where applicable.

## Desktop, SDK, and shaders

| Entity | Convention | Example |
| --- | --- | --- |
| Rust engine file, Tauri command | snake_case | `render_engine.rs`, `apply_wallpaper` |
| Rust struct, TypeScript interface or class | PascalCase | `RenderEngine`, `WallpaperConfig` |
| React component or screen | PascalCase | `WallpaperPreview.tsx`, `SettingsScreen.tsx` |
| TypeScript variable, function, hook | camelCase | `activeWallpaper`, `applyWallpaper()`, `useWallpaper.ts` |
| TypeScript utility, CSS class, CSS variable | kebab-case | `color-utils.ts`, `wallpaper-preview`, `--accent-color` |
| WGSL filename or entry point | snake_case | `particle_effect.wgsl`, `vertex_main` |
| Theme identifier, wallpaper event | kebab-case, dot.case respectively | `midnight-blue`, `glint.wallpaper.changed` |

Proposed layout examples: `crates/glint-core/`, `crates/glint-renderer/`, `crates/glint-runtime/`, `crates/glint-platform/src/wayland.rs` (alongside `x11.rs`, `windows.rs`, and `macos.rs`), `apps/desktop/src/{components,hooks,utils}/`, `packages/sdk/`, and `shaders/`.

## Compatibility and verification

Use snake_case for Rust fields and TOML keys (for example, `active_wallpaper`). Use camelCase for new JSON fields and TypeScript interfaces where applicable. Convert at the serialization boundary and test the serialized keys. Use format-specific types or adapters if TOML and JSON require different spellings. Preserve existing flags, properties, endpoints, and identifiers unless the change includes a coordinated migration.

Run the repository’s configured checks. Use rustfmt and Clippy for Rust, the configured frontend formatter and linter for TypeScript/CSS, and shell checks where configured. Verify exact case in links and imports.

Examples illustrate conventions and proposed layouts, not current implementation or support.
