//! One open document of a theme.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use glint_events::{Subscription, Topic};
use glint_platform::{Accessibility, CapabilityId};
use glint_schema::{ColorScheme, PackageRelease, Platform, TOKEN_REGISTRY, TokenFile};
use serde_json::{Map, Value, json};

use super::{
    BridgeError, BridgeErrorKind, MAX_SUBSCRIPTIONS, REQUEST_BURST, REQUESTS_PER_SECOND, Seen,
    TOKEN_LIFETIME,
};

/// The surface's place in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(missing_docs, reason = "plain geometry")]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// What the adapter knows about where a page is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderContext {
    /// The system.
    pub platform: Platform,
    /// Physical pixels per logical pixel.
    pub scale: f64,
    /// Where the surface is.
    pub bounds: Bounds,
    /// The user asked the system for less motion.
    pub reduced_motion: bool,
    /// The user's language as a BCP 47 tag.
    pub locale: String,
    /// The color scheme in effect.
    pub scheme: ColorScheme,
}

/// Whom a page belongs to and what that theme may do. The core fills it from the
/// installed release; nothing in it comes from the page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageScope {
    /// The exact installed release.
    pub release: PackageRelease,
    /// Every surface the manifest declares.
    pub surfaces: BTreeSet<String>,
    /// Every capability the manifest declares, required or optional.
    pub declared: BTreeSet<CapabilityId>,
    /// Those the user allowed for this release.
    pub granted: BTreeSet<CapabilityId>,
    /// The theme's design tokens.
    pub tokens: TokenFile,
    /// Where it is shown.
    pub context: RenderContext,
}

impl PageScope {
    /// The settings of the system with what the adapter saw for this page.
    fn needs(&self, system: Accessibility) -> Accessibility {
        Accessibility {
            reduced_motion: system.reduced_motion || self.context.reduced_motion,
            ..system
        }
    }

    /// The style sheet that wins over the theme's own.
    pub(super) fn style(&self, system: Accessibility) -> String {
        self.needs(system).css(&self.tokens, self.scheme())
    }

    /// The user's scheme when the theme has it, otherwise the theme's own.
    fn scheme(&self) -> ColorScheme {
        if self.tokens.colors.contains_key(&self.context.scheme) {
            self.context.scheme
        } else {
            self.tokens.default_scheme()
        }
    }

    pub(super) fn context_json(
        &self,
        system: Accessibility,
        usable: impl Fn(&CapabilityId) -> bool,
    ) -> Value {
        let context = &self.context;
        let grants: Vec<&str> = self
            .granted
            .iter()
            .filter(|id| usable(id))
            .map(CapabilityId::as_str)
            .collect();
        json!({
            "platform": context.platform.as_str(),
            "scale": context.scale,
            "bounds": {
                "x": context.bounds.x,
                "y": context.bounds.y,
                "width": context.bounds.width,
                "height": context.bounds.height,
            },
            "reducedMotion": self.needs(system).reduced_motion,
            "locale": context.locale,
            "grants": grants,
        })
    }

    /// The theme's tokens, except where the user's settings say otherwise.
    pub(super) fn tokens_json(&self, system: Accessibility) -> Value {
        let scheme = self.scheme();
        let changed = self
            .needs(system)
            .restrict(|name| self.tokens.value(scheme, name));
        let values: Map<String, Value> = TOKEN_REGISTRY
            .iter()
            .filter_map(|spec| {
                let value = match changed.get(spec.name) {
                    Some(value) => value.as_str(),
                    None => self.tokens.value(scheme, spec.name)?,
                };
                Some((spec.name.to_owned(), json!(value)))
            })
            .collect();
        json!({ "scheme": scheme.as_str(), "values": values })
    }
}

pub(super) enum Port<L> {
    Events(Vec<Topic>, Subscription<L>),
    Capabilities(Vec<CapabilityId>, Vec<Seen>),
    Channel(String),
}

struct Token {
    text: String,
    issued: Instant,
}

impl Token {
    fn new(now: Instant) -> Result<Self, BridgeError> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| {
            BridgeError::new(
                BridgeErrorKind::Failure,
                "the system gave no random numbers",
            )
        })?;
        Ok(Self {
            text: bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
            issued: now,
        })
    }

    fn accepts(&self, text: &str, now: Instant) -> bool {
        // No early exit, so the time says nothing about how much was right.
        let differences = self
            .text
            .bytes()
            .zip(text.bytes())
            .fold(0, |all, (a, b)| all | (a ^ b));
        self.text.len() == text.len()
            && differences == 0
            && now.saturating_duration_since(self.issued) < TOKEN_LIFETIME
    }
}

pub(super) struct Page<L> {
    pub(super) scope: PageScope,
    /// The settings of the system that the page was told last.
    pub(super) settings: Accessibility,
    /// Those in its script, until it listens.
    pub(super) drawn: Option<Accessibility>,
    pub(super) ports: BTreeMap<String, Port<L>>,
    token: Option<Token>,
    /// The one before, for requests that were on their way during a renewal.
    previous: Option<Token>,
    /// Requests it may still send at once.
    budget: f64,
    counted: Instant,
}

impl<L> Page<L> {
    pub(super) fn new(
        scope: PageScope,
        settings: Accessibility,
        now: Instant,
    ) -> Result<Self, BridgeError> {
        Ok(Self {
            scope,
            settings,
            drawn: Some(settings),
            ports: BTreeMap::new(),
            token: Some(Token::new(now)?),
            previous: None,
            budget: f64::from(REQUEST_BURST),
            counted: now,
        })
    }

    pub(super) fn digest(&self) -> &str {
        self.scope.release.digest.as_str()
    }

    pub(super) fn token(&self) -> &str {
        self.token.as_ref().map_or("", |token| &token.text)
    }

    pub(super) fn token_is_old(&self, now: Instant) -> bool {
        self.token
            .as_ref()
            .is_none_or(|token| now.saturating_duration_since(token.issued) >= TOKEN_LIFETIME / 2)
    }

    /// A new token. The old one runs out by itself with `overlap`; without, after
    /// a permission changed, it ends now.
    pub(super) fn renew(&mut self, now: Instant, overlap: bool) -> Result<(), BridgeError> {
        let old = self.token.take();
        self.previous = if overlap { old } else { None };
        self.token = Some(Token::new(now)?);
        Ok(())
    }

    pub(super) fn check_token(&self, text: &str, now: Instant) -> Result<(), BridgeError> {
        let valid = [&self.token, &self.previous]
            .into_iter()
            .flatten()
            .any(|token| token.accepts(text, now));
        if valid {
            Ok(())
        } else {
            Err(BridgeError::denied("the token of this page is not valid"))
        }
    }

    /// Whether the page may send another request now.
    pub(super) fn take_request(&mut self, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.counted).as_secs_f64();
        self.counted = now;
        self.budget =
            (self.budget + passed * f64::from(REQUESTS_PER_SECOND)).min(f64::from(REQUEST_BURST));
        if self.budget < 1.0 {
            return false;
        }
        self.budget -= 1.0;
        true
    }

    /// Whether a subscription with this request ID can be added.
    pub(super) fn check_port(&self, request: &str) -> Result<(), BridgeError> {
        if self.ports.contains_key(request) {
            return Err(BridgeError::unsupported("this request ID is in use"));
        }
        if self.ports.len() >= MAX_SUBSCRIPTIONS {
            return Err(BridgeError::new(
                BridgeErrorKind::Failure,
                format!("a page holds at most {MAX_SUBSCRIPTIONS} subscriptions"),
            ));
        }
        Ok(())
    }
}
