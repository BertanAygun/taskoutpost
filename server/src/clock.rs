use chrono::{DateTime, Utc};

/// Source of the current instant for scheduling rules (ADR 13).
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[cfg_attr(feature = "test-clock", allow(dead_code))]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// Clock that returns a fixed instant when set and the system time otherwise.
#[cfg(any(test, feature = "test-clock"))]
#[derive(Default)]
pub struct ManualClock(std::sync::Mutex<Option<DateTime<Utc>>>);

#[cfg(any(test, feature = "test-clock"))]
impl ManualClock {
    pub fn set(&self, now: Option<DateTime<Utc>>) {
        if let Ok(mut value) = self.0.lock() {
            *value = now;
        }
    }
}

#[cfg(any(test, feature = "test-clock"))]
impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
            .lock()
            .ok()
            .and_then(|value| *value)
            .unwrap_or_else(Utc::now)
    }
}
