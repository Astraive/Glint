//! What a theme renderer may load (RND-001, RND-002).
//!
//! Theme code is untrusted. It runs in a webview that a native adapter owns,
//! and it may load nothing but the files of its own installed package:
//!
//! - [`AssetOrigin`] is the `glint://<package>/` origin of one installed
//!   release. It answers from the files that the package reader accepted, by
//!   exact name, and checks each file's digest before it is served. A request
//!   URL never becomes a file system path.
//! - [`RendererPolicy`] is what an adapter holds per webview. It decides every
//!   navigation, frame, new window and resource request, answers asset
//!   requests with the [`CONTENT_SECURITY_POLICY`], and keeps a bounded
//!   [`RefusalLog`].
//!
//! - [`bridge::Bridge`] answers what a page asks through `@glint/sdk`, after it
//!   checked the page's token, the manifest, the user's consent and the system's
//!   capabilities, for every request again.
//!
//! - [`RendererSupervisor`] says what to do after a renderer died: load it again
//!   after a pause, or leave the theme (RND-004). [`Engine`] says which engine
//!   versions may run other people's themes (RND-010).
//!
//! The adapter has to ask: a CSP alone does not cover navigations and new
//! windows, and an engine event alone does not cover `eval`. The table of what
//! each engine enforces, and the gaps, is in
//! `docs/security/renderer-policy.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod bridge;
mod lockdown;
mod origin;
mod policy;
mod runtime;
mod supervisor;

pub use lockdown::{RESPONSE_HEADERS, WEBRTC_REMOVER, webview2_arguments};
pub use origin::{AssetOrigin, AssetResponse, OriginError, SCHEME};
pub use policy::{
    CONTENT_SECURITY_POLICY, Refusal, RefusalLog, RefusalReason, RendererPolicy, RequestKind,
    VIOLATION_REPORTER, WEBVIEW_PORT, new_document,
};
pub use runtime::{Engine, OutdatedRuntime};
pub use supervisor::{
    FIRST_PAUSE, LONGEST_PAUSE, RecoveryAction, RendererSupervisor, STABLE_AFTER,
};
