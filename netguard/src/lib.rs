use std::net::{IpAddr, SocketAddr};
use std::sync::LazyLock;

use ipnet::IpNet;
use url::{Host, Url};

static BLOCKED: LazyLock<Vec<IpNet>> = LazyLock::new(|| {
    include_str!("../blocked.txt")
        .lines()
        .map(|line| {
            line.split_once('#')
                .map_or(line, |(prefix, _)| prefix)
                .trim()
        })
        .filter(|line| !line.is_empty())
        .map(|line| line.parse().expect("blocked routes are valid CIDRs"))
        .collect()
});

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    BLOCKED.iter().any(|net| net.contains(&ip))
}

pub struct GuardedResolver;

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let resolved = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let allowed: Vec<SocketAddr> =
                resolved.filter(|addr| !is_blocked_ip(addr.ip())).collect();
            if allowed.is_empty() {
                return Err(Box::<dyn std::error::Error + Send + Sync>::from(format!(
                    "{host} resolves only to non-public addresses"
                )));
            }
            Ok(Box::new(allowed.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

pub fn blocked_literal(url: &Url) -> Option<String> {
    match url.host()? {
        Host::Ipv4(ip) if is_blocked_ip(IpAddr::V4(ip)) => Some(ip.to_string()),
        Host::Ipv6(ip) if is_blocked_ip(IpAddr::V6(ip)) => Some(ip.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_addresses_cover_the_internal_ranges() {
        let blocked = [
            "127.0.0.1",
            "10.0.0.5",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "198.18.0.1",
            "240.0.0.1",
            "0.0.0.0",
            "::1",
            "::ffff:127.0.0.1",
            "fd00::1",
            "fe80::1",
            "2002:7f00:1::",
            "64:ff9b::7f00:1",
            "2002:808:808::",
            "64:ff9b::808:808",
        ];
        for raw in blocked {
            assert!(
                is_blocked_ip(raw.parse().unwrap()),
                "{raw} should be blocked"
            );
        }
        let allowed = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700:4700::1111",
        ];
        for raw in allowed {
            assert!(
                !is_blocked_ip(raw.parse().unwrap()),
                "{raw} should be allowed"
            );
        }
    }

    #[test]
    fn blocked_addresses_include_every_special_purpose_range_spindle_refuses() {
        let blocked = [
            ("192.0.0.192", "192.0.0.0/24 ietf protocol assignments"),
            (
                "192.88.99.1",
                "192.88.99.0/24 deprecated 6to4 relay anycast",
            ),
            ("100::1", "100::/64 discard-only prefix"),
            ("2001::1", "2001::/23 ietf protocol assignments"),
            ("2001:db8::1", "2001:db8::/32 documentation"),
            (
                "64:ff9b:1::a9fe:a9fe",
                "64:ff9b:1::/48 local-use translation",
            ),
        ];
        let open: Vec<_> = blocked
            .iter()
            .filter(|(raw, _)| !is_blocked_ip(raw.parse().unwrap()))
            .map(|(raw, range)| format!("{raw} ({range})"))
            .collect();
        assert!(open.is_empty(), "these are dialable: {open:?}");
    }

    #[tokio::test]
    async fn resolver_rejects_hosts_that_only_resolve_privately() {
        use reqwest::dns::Resolve;
        let name = "localhost"
            .parse::<reqwest::dns::Name>()
            .expect("localhost parses");
        let resolved = GuardedResolver.resolve(name).await;
        assert!(resolved.is_err(), "localhost resolves to loopback");
    }
}
