//! The clock behind the timestamps Glint persists.

/// Seconds since the Unix epoch (0 if the clock is before it).
pub fn unix_now() -> i64 {
    #[cfg(feature = "fake-clock")]
    if let Some(now) = fake::NOW.get() {
        return now;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(feature = "fake-clock")]
pub use fake::FakeClock;

#[cfg(feature = "fake-clock")]
mod fake {
    use std::cell::Cell;
    use std::marker::PhantomData;

    thread_local! {
        pub(super) static NOW: Cell<Option<i64>> = const { Cell::new(None) };
    }

    /// Fixes [`unix_now`](super::unix_now) on the current thread until it is
    /// dropped, so tests can assert exact timestamps (QA-001). Other threads
    /// keep the system clock. Only built with the `fake-clock` feature, which
    /// nothing but test packages may enable.
    #[derive(Debug)]
    pub struct FakeClock {
        // Not `Send`: dropping it must restore the thread it was made on.
        _thread: PhantomData<*const ()>,
    }

    impl FakeClock {
        /// Stop this thread's clock at `unix_seconds`.
        ///
        /// # Panics
        ///
        /// When this thread already has a fake clock.
        pub fn at(unix_seconds: i64) -> Self {
            assert!(NOW.get().is_none(), "this thread already has a FakeClock");
            NOW.set(Some(unix_seconds));
            Self {
                _thread: PhantomData,
            }
        }

        /// Move the clock by `seconds`.
        pub fn advance(&self, seconds: i64) {
            NOW.set(NOW.get().map(|now| now + seconds));
        }
    }

    impl Drop for FakeClock {
        fn drop(&mut self) {
            NOW.set(None);
        }
    }
}
