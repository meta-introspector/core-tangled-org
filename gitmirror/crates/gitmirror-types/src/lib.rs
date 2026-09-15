pub mod jacquard_ext;

pub use bobbin_knot_proxy::KnotHost;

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
