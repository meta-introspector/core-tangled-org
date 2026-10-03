// std::time::Instant panics on wasm32-unknown-unknown; time comes from js here

use knot_runtime::{Clock, UnixMicros};

pub fn now_millis() -> f64 {
    js_sys::Date::now()
}

pub fn now_seconds() -> i64 {
    (now_millis() / 1000.0) as i64
}

#[derive(Clone, Copy, Debug)]
pub struct Deadline(Option<f64>);

impl Deadline {
    pub fn after_millis(millis: u64) -> Self {
        Self(Some(now_millis() + millis as f64))
    }

    pub fn passed(self) -> bool {
        self.0.is_some_and(|at| now_millis() >= at)
    }
}

#[derive(Clone, Copy, Default)]
pub struct JsClock;

impl Clock for JsClock {
    fn now_unix_micros(&self) -> UnixMicros {
        UnixMicros::new((now_millis() * 1000.0) as u64)
    }
}
