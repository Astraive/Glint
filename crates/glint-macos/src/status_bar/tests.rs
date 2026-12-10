// Repository-authored synthetic state, MIT licensed. No AppKit calls.
use std::cell::RefCell;
use std::collections::BTreeSet;

use glint_platform::{CapabilityError, CapabilityErrorCode, CapabilityId};

use super::{StatusItemDriver, StatusItemSlot};

const FOREIGN: u32 = 99;

struct Fixture {
    live: BTreeSet<u32>,
    next: u32,
    removed: Vec<u32>,
    insert_error: Option<CapabilityError>,
    setup_error: Option<CapabilityError>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            live: BTreeSet::from([FOREIGN]),
            next: 1,
            removed: Vec::new(),
            insert_error: None,
            setup_error: None,
        }
    }
}

struct SyntheticRegistration<'a> {
    fixture: &'a RefCell<Fixture>,
    id: u32,
}

impl Drop for SyntheticRegistration<'_> {
    fn drop(&mut self) {
        let mut state = self.fixture.borrow_mut();
        assert!(state.live.remove(&self.id));
        state.removed.push(self.id);
    }
}

struct SyntheticDriver<'a>(&'a RefCell<Fixture>);

impl<'a> StatusItemDriver for SyntheticDriver<'a> {
    type Registration = SyntheticRegistration<'a>;

    fn insert(&self) -> Result<Self::Registration, CapabilityError> {
        let mut state = self.0.borrow_mut();
        if let Some(error) = state.insert_error.take() {
            return Err(error);
        }
        let id = state.next;
        state.next += 1;
        assert!(state.live.insert(id));
        Ok(SyntheticRegistration {
            fixture: self.0,
            id,
        })
    }

    fn configure(&self, _item: &Self::Registration) -> Result<(), CapabilityError> {
        match self.0.borrow_mut().setup_error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

fn failure(code: CapabilityErrorCode) -> CapabilityError {
    CapabilityError::new(
        code,
        Some(CapabilityId::parse("native.status-item.create").unwrap()),
        "Synthetic driver failure",
    )
}

#[test]
fn explicit_remove_clears_only_the_owned_item_once() {
    let fixture = RefCell::new(Fixture::default());
    let mut slot = StatusItemSlot::new(SyntheticDriver(&fixture));

    slot.create().unwrap();
    assert_eq!(fixture.borrow().live, BTreeSet::from([1, FOREIGN]));
    slot.remove();
    slot.remove();
    drop(slot);

    let state = fixture.into_inner();
    assert_eq!(state.live, BTreeSet::from([FOREIGN]));
    assert_eq!(state.removed, [1]);
}

#[test]
fn dropping_active_backend_releases_its_registration() {
    let fixture = RefCell::new(Fixture::default());
    let mut slot = StatusItemSlot::new(SyntheticDriver(&fixture));
    slot.create().unwrap();
    drop(slot);

    let state = fixture.into_inner();
    assert_eq!(state.live, BTreeSet::from([FOREIGN]));
    assert_eq!(state.removed, [1]);
}

#[test]
fn duplicate_create_fails_without_allocating_or_replacing_the_item() {
    let fixture = RefCell::new(Fixture::default());
    let mut slot = StatusItemSlot::new(SyntheticDriver(&fixture));
    slot.create().unwrap();
    let error = slot.create().unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::Conflict);
    assert_eq!(
        error.capability().unwrap().as_str(),
        "native.status-item.create"
    );

    let state = fixture.borrow();
    assert_eq!(state.live, BTreeSet::from([1, FOREIGN]));
    assert_eq!(state.next, 2);
    assert!(state.removed.is_empty());
}

#[test]
fn setup_failure_rolls_back_and_allows_a_fresh_item() {
    let fixture = RefCell::new(Fixture::default());
    let mut slot = StatusItemSlot::new(SyntheticDriver(&fixture));
    let error = failure(CapabilityErrorCode::AdapterFailure);
    fixture.borrow_mut().setup_error = Some(error.clone());
    assert_eq!(slot.create().unwrap_err(), error);
    assert_eq!(fixture.borrow().live, BTreeSet::from([FOREIGN]));
    assert_eq!(fixture.borrow().removed, [1]);

    slot.create().unwrap();
    assert_eq!(fixture.borrow().live, BTreeSet::from([2, FOREIGN]));
    slot.remove();
    assert_eq!(fixture.borrow().removed, [1, 2]);
}

#[test]
fn insert_failures_stay_typed_and_never_acquire_a_registration() {
    use CapabilityErrorCode::{
        AdapterFailure, PermissionDenied, TemporaryUnavailable, Timeout, UnsupportedPlatform,
    };

    let fixture = RefCell::new(Fixture::default());
    let mut slot = StatusItemSlot::new(SyntheticDriver(&fixture));

    for code in [
        UnsupportedPlatform,
        PermissionDenied,
        TemporaryUnavailable,
        Timeout,
        AdapterFailure,
    ] {
        let error = failure(code);
        fixture.borrow_mut().insert_error = Some(error.clone());
        assert_eq!(slot.create().unwrap_err(), error);
    }
    drop(slot);

    let state = fixture.into_inner();
    assert_eq!(state.live, BTreeSet::from([FOREIGN]));
    assert!(state.removed.is_empty());
}
