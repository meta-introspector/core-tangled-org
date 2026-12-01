use std::error::Error as StdError;
use std::io;
use std::net::SocketAddr;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

pub struct PrivateAddressFilter {
    allow_private: bool,
}

impl PrivateAddressFilter {
    pub fn new(allow_private: bool) -> Self {
        Self { allow_private }
    }
}

impl Resolve for PrivateAddressFilter {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_private = self.allow_private;
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let resolved: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            partition_safe(host, allow_private, resolved)
        })
    }
}

fn partition_safe(
    host: String,
    allow_private: bool,
    resolved: Vec<SocketAddr>,
) -> Result<Addrs, Box<dyn StdError + Send + Sync>> {
    if !allow_private
        && resolved
            .iter()
            .any(|addr| netguard::is_blocked_ip(addr.ip()))
    {
        return Err(Box::new(io::Error::other(format!(
            "{host} resolves to a non-public address"
        ))));
    }
    if resolved.is_empty() {
        return Err(Box::new(io::Error::other(format!(
            "no resolvable addresses for {host}"
        ))));
    }
    Ok(Box::new(resolved.into_iter()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sa(ip: &str, port: u16) -> SocketAddr {
        SocketAddr::new(ip.parse().unwrap(), port)
    }

    #[test]
    fn blocks_when_any_resolved_address_is_private_under_strict() {
        let mixed = vec![sa("8.8.8.8", 0), sa("127.0.0.1", 0)];
        let res = partition_safe("mixed.example".into(), false, mixed);
        assert!(res.is_err(), "any private address must fail strict resolve");
    }

    #[test]
    fn allows_all_when_permissive() {
        let mixed = vec![sa("8.8.8.8", 0), sa("127.0.0.1", 0)];
        let res = partition_safe("mixed.example".into(), true, mixed).expect("permissive");
        let collected: Vec<SocketAddr> = res.collect();
        assert_eq!(collected.len(), 2);
    }

    #[test]
    fn permits_public_only_resolution_under_strict() {
        let public = vec![sa("8.8.8.8", 0), sa("1.1.1.1", 0)];
        let res = partition_safe("public.example".into(), false, public).expect("public");
        let collected: Vec<SocketAddr> = res.collect();
        assert_eq!(collected.len(), 2);
    }

    #[test]
    fn blocks_resolved_addresses_netguard_refuses_under_strict() {
        let dialed: Vec<_> = [
            "198.18.0.1",
            "240.0.0.1",
            "2002:7f00:1::",
            "64:ff9b::7f00:1",
        ]
        .into_iter()
        .filter(|ip| partition_safe("knot.example".into(), false, vec![sa(ip, 0)]).is_ok())
        .collect();
        assert!(dialed.is_empty(), "the proxy would dial {dialed:?}");
    }

    #[test]
    fn empty_resolution_is_an_error() {
        let res = partition_safe("nx.example".into(), false, vec![]);
        assert!(res.is_err(), "empty address list must surface an error");
    }
}
