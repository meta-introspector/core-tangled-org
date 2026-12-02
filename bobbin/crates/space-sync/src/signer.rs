use std::sync::Arc;

use bobbin_runtime::{Clock, Entropy};
use jacquard_common::DefaultStr;
use jacquard_common::service_auth::PublicKey;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use k256::ecdsa::SigningKey;
use replicas::{Sealed, Topic};
use serde_json::{Value, json};
use service_jwt::{
    Audience, Bound, Checks, Claims, Expect, Jti, MethodRule, Sign, Token, key_from_multibase, mint,
};
use url::Url;

const SECP256K1_PUBLIC: [u8; 2] = [0xe7, 0x01];
const TOKEN_TTL_SECS: u64 = 60;
const VIEWER_SCOPE: &str = "org.tangled.viewer";

pub struct ServiceSigner {
    did: Did,
    key: SigningKey,
    endpoint: Option<Url>,
    jti: Jti,
}

impl ServiceSigner {
    pub fn new(
        did: Did,
        encoded: &str,
        endpoint: Option<Url>,
        entropy: &dyn Entropy,
    ) -> Result<Self, String> {
        let key = key_from_multibase(encoded).map_err(|e| format!("service priv key {e}"))?;
        Ok(Self {
            did,
            key,
            endpoint,
            jti: Jti::seeded(entropy.next_u64()),
        })
    }

    pub fn did(&self) -> &Did {
        &self.did
    }

    pub fn shared_token(&self, label: &str) -> String {
        replicas::shared_token(&self.key.to_bytes(), label)
    }

    /// only instances holding this key can write to or read the topic
    pub fn seal(
        &self,
        topic: Arc<dyn Topic>,
        clock: Arc<dyn Clock>,
        entropy: Arc<dyn Entropy>,
    ) -> Sealed {
        Sealed::new(topic, &self.key.to_bytes(), clock, entropy)
    }

    pub fn token(&self, audience: &Did, lxm: &Nsid<DefaultStr>, now_secs: u64) -> String {
        self.bound_token(audience, lxm, now_secs, &Bound::default())
    }

    pub fn repo_token(
        &self,
        audience: &Did,
        lxm: &Nsid<DefaultStr>,
        now_secs: u64,
        repo: &Did,
        rev: Option<&str>,
    ) -> String {
        let claims = [("repos", json!([repo.as_str()]))]
            .into_iter()
            .chain(rev.map(|rev| ("ref", json!(rev))));
        let bound = Bound::new(claims).expect("repos and ref are not reserved claims");
        self.bound_token(audience, lxm, now_secs, &bound)
    }

    pub fn bound_token(
        &self,
        audience: &Did,
        lxm: &Nsid<DefaultStr>,
        now_secs: u64,
        bound: &Bound,
    ) -> String {
        let jti = self.jti.next();
        let claims = Claims {
            iss: self.did.as_str(),
            aud: audience.as_str(),
            sub: None,
            lxm: Some(lxm.as_str()),
            iat: now_secs,
            exp: now_secs + TOKEN_TTL_SECS,
            jti: Some(&jti),
        };
        mint(self, &claims, bound)
    }

    /// no `lxm`, which stops service auth from ever using it
    pub fn viewer_token(&self, viewer: &Did, now_secs: u64, ttl_secs: u64) -> String {
        let claims = Claims {
            iss: self.did.as_str(),
            aud: self.did.as_str(),
            sub: Some(viewer.as_str()),
            lxm: None,
            iat: now_secs,
            exp: now_secs + ttl_secs,
            jti: None,
        };
        let scope = Bound::new([("scope", json!(VIEWER_SCOPE))]);
        mint(self, &claims, &scope.expect("scope isn't a standard claim"))
    }

    pub fn viewer(&self, token: &str, now_secs: u64) -> Option<Did> {
        let token = Token::parse(token).ok()?;
        let key = PublicKey::K256(*self.key.verifying_key());
        let verified = token.verify(&key).ok()?;
        let ours = |did: &str| did == self.did.as_str();
        let checks = Checks {
            typ: None,
            skew_secs: 0,
            iat_not_future: false,
            max_lifetime_secs: None,
            bound: &[("scope", Expect::Equals(VIEWER_SCOPE))],
            ..Checks::new(Audience::Matches(&ours), MethodRule::Ignored)
        };
        checks.check(&token, i64::try_from(now_secs).ok()?).ok()?;
        ours(verified.iss()).then_some(())?;
        Did::new_owned(verified.sub()?).ok()
    }

    pub fn did_document(&self) -> Value {
        let did = self.did.as_str();
        let mut key = SECP256K1_PUBLIC.to_vec();
        key.extend_from_slice(self.key.verifying_key().to_encoded_point(true).as_bytes());
        let mut doc = json!({
            "@context": ["https://www.w3.org/ns/did/v1"],
            "id": did,
            "verificationMethod": [{
                "id": format!("{did}#atproto"),
                "type": "Multikey",
                "controller": did,
                "publicKeyMultibase": format!("z{}", bs58::encode(key).into_string()),
            }],
        });
        if let Some(endpoint) = self.endpoint.as_ref() {
            doc["service"] = json!([{
                "id": format!("{did}#tangled_indexer"),
                "type": "TangledIndexer",
                "serviceEndpoint": endpoint.as_str(),
            }]);
        }
        doc
    }
}

impl Sign for ServiceSigner {
    fn alg(&self) -> &'static str {
        self.key.alg()
    }

    fn sign(&self, input: &[u8]) -> Vec<u8> {
        self.key.sign(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use bobbin_runtime::SeededEntropy;
    use bobbin_testkit::{did, nsid};

    fn signer(seed: u64) -> ServiceSigner {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let mut bytes = vec![0x81, 0x26];
        bytes.extend_from_slice(&key.to_bytes());
        ServiceSigner::new(
            Did::new_owned("did:web:indexer").unwrap(),
            &format!("z{}", bs58::encode(bytes).into_string()),
            None,
            &SeededEntropy::new(seed),
        )
        .unwrap()
    }

    fn claims_of(token: &str) -> Value {
        let claims = token.split('.').nth(1).unwrap();
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap()
    }

    fn jti(token: &str) -> String {
        claims_of(token)["jti"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_bound_token_carries_its_claims_next_to_the_standard_ones() {
        let bound = Bound::new([("repos", json!(["did:plc:reef"])), ("ref", json!("main"))]);
        let minted = signer(1).bound_token(
            &did("did:web:mirror"),
            &nsid("org.tangled.temp.git.getArchive"),
            1_000,
            &bound.unwrap(),
        );
        let claims = claims_of(&minted);
        assert_eq!(claims["repos"], json!(["did:plc:reef"]));
        assert_eq!(claims["ref"], "main");
        assert_eq!(claims["aud"], "did:web:mirror");
        assert_eq!(claims["exp"], 1_060);
    }

    #[test]
    fn a_viewer_token_names_its_viewer_until_it_expires() {
        let signer = signer(1);
        let minted = signer.viewer_token(&did("did:plc:nel"), 1_000, 60);
        assert!(claims_of(&minted).get("lxm").is_none());
        assert_eq!(signer.viewer(&minted, 1_059), Some(did("did:plc:nel")));
        assert_eq!(signer.viewer(&minted, 1_060), None);
    }

    #[test]
    fn a_service_token_to_ourselves_names_no_viewer() {
        let signer = signer(1);
        let minted = mint(
            &signer,
            &Claims {
                iss: "did:web:indexer",
                aud: "did:web:indexer",
                sub: Some("did:plc:nel"),
                lxm: Some("org.tangled.repo.getRepo"),
                iat: 1_000,
                exp: 1_060,
                jti: Some("a"),
            },
            &Bound::default(),
        );
        assert_eq!(signer.viewer(&minted, 1_001), None);
    }

    #[test]
    fn multi_instance_same_key_diff_jti() {
        let left = signer(1);
        let right = signer(2);
        let audience = did("did:web:knot");
        let lxm = nsid("org.tangled.space.listSpaces");
        let lefts: std::collections::HashSet<String> = (0..32)
            .map(|n| jti(&left.token(&audience, &lxm, 1_000 + n)))
            .collect();
        for n in 0..32 {
            let minted = jti(&right.token(&audience, &lxm, 1_000 + n));
            assert!(
                !lefts.contains(&minted),
                "jti {minted} exists on both instances"
            );
        }
    }
}
