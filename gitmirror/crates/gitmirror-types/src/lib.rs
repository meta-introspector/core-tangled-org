pub mod jacquard_ext;

pub use bobbin_knot_proxy::KnotHost;

use bobbin_runtime::Clock;

/// Ceiling on the exponential retry backoff.
const MAX_BACKOFF_SECS: i64 = 60 * 60;

/// The clock reading `retry_after_us` is written from and compared against.
pub fn now_us(clock: &dyn Clock) -> i64 {
    i64::try_from(clock.now_unix_micros().raw()).unwrap_or(i64::MAX)
}

/// 2^n seconds in micros, capped.
pub fn backoff_us(retry_count: i32) -> i64 {
    let shift = retry_count.clamp(0, 62) as u32;
    // cap before scaling; the shift alone would overflow the multiply
    (1i64 << shift).min(MAX_BACKOFF_SECS) * 1_000_000
}

#[derive(Debug, Clone, Copy)]
pub struct KnotPolicy {
    pub allow_private: bool,
    pub require_https: bool,
}

impl KnotPolicy {
    pub fn safe_knot_host(&self, endpoint: &str) -> Result<KnotHost, &'static str> {
        let host = KnotHost::parse(endpoint).map_err(|_| "is not a usable base URL")?;
        if self.require_https && host.url().scheme() != "https" {
            return Err("is not https");
        }
        if !self.allow_private && host.private_literal_reason().is_some() {
            return Err("is a private address");
        }
        Ok(host)
    }
}
