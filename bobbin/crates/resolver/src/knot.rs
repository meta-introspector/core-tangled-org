use jacquard_common::types::did::Did;
use url::Url;

#[derive(Clone)]
pub struct KnotIdentity {
    pub host: Option<String>,
    pub is_repo: bool,
}

impl KnotIdentity {
    pub fn from_services<'a>(
        did: &Did,
        services: impl Iterator<Item = (&'a str, Option<&'a str>)> + Clone,
    ) -> Self {
        let find = |id| {
            services.clone().find(|(service_id, _)| {
                *service_id == id || service_id.strip_prefix(did.as_str()) == Some(id)
            })
        };
        let knot = find("#tangled_knot");
        // TODO(post-1.0): remove legacy `#atproto_pds` fallback
        let host = knot
            .or_else(|| find("#atproto_pds"))
            .and_then(|(_, endpoint)| {
                let url = Url::parse(endpoint?).ok()?;
                Some(url[url::Position::BeforeHost..url::Position::AfterPort].to_owned())
            });
        Self {
            host,
            is_repo: knot.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::did;

    #[test]
    fn a_knot_service_wins_over_the_legacy_pds() {
        let services = [
            ("#atproto_pds", Some("https://pds.example.com")),
            (
                "did:plc:kelp#tangled_knot",
                Some("https://knot.example.com:8443/repo/abc"),
            ),
        ];
        let identity = KnotIdentity::from_services(&did("did:plc:kelp"), services.into_iter());
        assert_eq!(identity.host.as_deref(), Some("knot.example.com:8443"));
        assert!(identity.is_repo);
    }

    #[test]
    fn a_legacy_pds_is_used_if_the_doc_has_no_knot_service() {
        let services = [
            (
                "did:plc:other#tangled_knot",
                Some("https://knot.example.com"),
            ),
            ("#atproto_pds", Some("https://pds.example.com")),
        ];
        let identity = KnotIdentity::from_services(&did("did:plc:kelp"), services.into_iter());
        assert_eq!(identity.host.as_deref(), Some("pds.example.com"));
        assert!(!identity.is_repo);
    }

    #[test]
    fn an_invalid_knot_service_does_not_fall_back_to_the_pds() {
        let services = [
            ("#tangled_knot", None),
            ("#atproto_pds", Some("https://pds.example.com")),
        ];
        let identity = KnotIdentity::from_services(&did("did:plc:kelp"), services.into_iter());
        assert_eq!(identity.host, None);
        assert!(identity.is_repo);
    }
}
