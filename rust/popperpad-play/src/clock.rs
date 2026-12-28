//! The time as this computer tells it, in whole seconds since 1970.

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> u64 + Send + Sync>);

impl Clock {
    #[must_use]
    pub fn real() -> Self {
        Self(Arc::new(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
        }))
    }

    /// Runs `speed` times as fast from now on, or from `least` if that is later. Practice ponds use it, so that a round
    /// takes seconds.
    #[must_use]
    pub fn fast(speed: u32, least: u64) -> Self {
        let (start, began) = (Self::real().now().max(least), Instant::now());
        Self(Arc::new(move || {
            start + (began.elapsed() * speed).as_secs()
        }))
    }

    #[must_use]
    pub fn of(tell: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Self(Arc::new(tell))
    }

    /// The same clock for somebody who only wants to be told the time.
    #[must_use]
    pub fn teller(&self) -> Arc<dyn Fn() -> u64 + Send + Sync> {
        self.0.clone()
    }

    #[must_use]
    pub fn now(&self) -> u64 {
        (self.0)()
    }
}
