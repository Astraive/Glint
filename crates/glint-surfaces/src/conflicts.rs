//! Portable preflight for work-area reservation conflicts (SRF-005).

use crate::{PlacementKind, SurfaceBackend, SurfaceDefinition};

/// What the host actually observed about the requested reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReservationObservation {
    /// The observed work area did not contain a reservation conflict.
    Free,
    /// The requested reservation conflicted with an existing one.
    Conflict,
    /// Availability could not be determined; do not assume it is free.
    Unknown,
}

/// A reason the conflict policy does not offer a path forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReservationDeferral {
    /// The host did not determine whether the reservation conflicted.
    ObservationUnavailable,
    /// The host does not offer the requested placement.
    RequestedPlacementUnsupported,
    /// No catalog-allowed non-reserving alternative is offered by the host.
    NoSafeAlternative,
}

/// A preflight outcome, not a grant, reservation or native operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReservationDecision {
    /// This placement did not request a reservation.
    NotRequested,
    /// Continue to the host's normal validation and reservation attempt.
    MayAttempt,
    /// Offer a non-reserving placement for explicit selection. The caller
    /// must revalidate the new placement and behavior before applying it.
    Offer(PlacementKind),
    /// Keep the existing placement and do not attempt the reservation.
    Deferred(ReservationDeferral),
}

/// Decide whether to attempt a reservation or offer a safe alternative.
///
/// Only a witnessed conflict produces an offer. Prefer overlay, then a
/// non-reserving floating placement. A candidate must be allowed for the
/// surface kind and offered by the host. This function does not allocate,
/// acquire work area, switch placement, or hide another surface or OS UI.
#[must_use]
pub fn plan_reservation(
    definition: &SurfaceDefinition,
    observation: ReservationObservation,
    backend: &dyn SurfaceBackend,
) -> ReservationDecision {
    if !definition.behavior.reserve_work_area {
        return ReservationDecision::NotRequested;
    }

    match observation {
        ReservationObservation::Unknown => {
            ReservationDecision::Deferred(ReservationDeferral::ObservationUnavailable)
        }
        ReservationObservation::Free if backend.supports_placement(definition.placement.kind) => {
            ReservationDecision::MayAttempt
        }
        ReservationObservation::Free => {
            ReservationDecision::Deferred(ReservationDeferral::RequestedPlacementUnsupported)
        }
        ReservationObservation::Conflict => [PlacementKind::Overlay, PlacementKind::Floating]
            .into_iter()
            .find(|&kind| definition.kind.allows(kind) && backend.supports_placement(kind))
            .map_or(
                ReservationDecision::Deferred(ReservationDeferral::NoSafeAlternative),
                ReservationDecision::Offer,
            ),
    }
}
