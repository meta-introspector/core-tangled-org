use http::header::AUTHORIZATION;
use http::{HeaderMap, Uri};
use url::form_urlencoded;

use crate::names::LINK_PARAM;
use crate::token::{Malformed, Token};

pub fn bearer_of(headers: &HeaderMap) -> Option<Result<Token, Malformed>> {
    let value = headers.get(AUTHORIZATION)?;
    let token = value
        .to_str()
        .ok()
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token.trim());
    Some(token.ok_or(Malformed::Scheme).and_then(Token::parse))
}

/// not for links pinned by `q`. `link::open` has to check the query and rewrite the uri
pub fn link_of(uri: &Uri) -> Option<Result<Token, Malformed>> {
    let mut tokens = form_urlencoded::parse(uri.query()?.as_bytes())
        .filter(|(name, _)| name == LINK_PARAM)
        .map(|(_, value)| value);
    let first = tokens.next()?;
    Some(match tokens.next() {
        Some(_) => Err(Malformed::Repeated),
        None => Token::parse(&first),
    })
}

#[cfg(feature = "axum")]
pub struct Presented {
    pub bearer: Option<Result<Token, Malformed>>,
    pub link: Option<Result<Token, Malformed>>,
}

#[cfg(feature = "axum")]
impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Presented {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self {
            bearer: bearer_of(&parts.headers),
            link: link_of(&parts.uri),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bound, Claims, mint};
    use http::header::{AUTHORIZATION, HeaderValue};
    use k256::ecdsa::SigningKey;

    fn raw() -> String {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let claims = Claims {
            iss: "did:web:mirror",
            aud: "did:web:knot",
            sub: None,
            lxm: None,
            iat: 1_000,
            exp: 1_060,
            jti: None,
        };
        mint(&key, &claims, &Bound::default())
    }

    fn headers(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        headers
    }

    fn uri(query: &str) -> Uri {
        format!("/xrpc/org.tangled.git.getBlob?{query}")
            .parse()
            .unwrap()
    }

    #[test]
    fn a_bearer_scheme_is_read_in_any_case() {
        let raw = raw();
        for scheme in ["Bearer", "bearer", "BEARER", "bEaReR"] {
            let token = bearer_of(&headers(&format!("{scheme} {raw}")));
            assert_eq!(token.unwrap().unwrap().unverified().iss, "did:web:mirror");
        }
    }

    #[test]
    fn a_bearer_token_is_trimmed() {
        let token = bearer_of(&headers(&format!("Bearer  {} ", raw())));
        assert!(token.unwrap().is_ok());
    }

    #[test]
    fn no_authorization_header_is_no_bearer() {
        assert!(bearer_of(&HeaderMap::new()).is_none());
    }

    #[test]
    fn what_isnt_a_bearer_token_is_malformed_not_absent() {
        for value in [
            "Bearer",
            "Bearer ",
            "Bearer garbage",
            "Basic dXNlcjpwYXNz",
            "garbage",
            "Token a.b.c",
        ] {
            let token = bearer_of(&headers(value));
            assert!(matches!(token, Some(Err(_))), "{value:?} read as {token:?}");
        }
    }

    #[test]
    fn a_header_that_isnt_text_is_malformed() {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_bytes(b"Bearer \xff\xfe").unwrap(),
        );
        assert!(matches!(bearer_of(&headers), Some(Err(_))));
    }

    #[test]
    fn a_link_is_the_one_token_in_the_query() {
        let link = link_of(&uri(&format!("cid=bafy&token={}", raw())));
        assert_eq!(link.unwrap().unwrap().unverified().iss, "did:web:mirror");
    }

    #[test]
    fn a_query_without_a_token_has_no_link() {
        assert!(link_of(&uri("cid=bafy")).is_none());
        assert!(link_of(&"/xrpc/org.tangled.git.getBlob".parse().unwrap()).is_none());
        assert!(link_of(&uri("")).is_none());
        assert!(link_of(&uri("tokens=a&mytoken=b&Token=c")).is_none());
    }

    #[test]
    fn two_tokens_are_malformed_not_the_first() {
        let raw = raw();
        let link = link_of(&uri(&format!("token={raw}&token={raw}")));
        assert_eq!(link.unwrap().unwrap_err(), Malformed::Repeated);
        let link = link_of(&uri(&format!("token={raw}&token=")));
        assert_eq!(link.unwrap().unwrap_err(), Malformed::Repeated);
    }

    #[test]
    fn a_percent_encoded_name_is_the_token_all_the_same() {
        let link = link_of(&uri(&format!("t%6Fken={}", raw())));
        assert!(
            link.unwrap().is_ok(),
            "the handler's query parser would see a token"
        );
        let both = link_of(&uri(&format!("token={}&t%6fken={}", raw(), raw())));
        assert_eq!(both.unwrap().unwrap_err(), Malformed::Repeated);
    }

    #[test]
    fn an_empty_or_garbage_token_is_malformed() {
        for query in ["token", "token=", "token=garbage", "token=a.b.c"] {
            assert!(matches!(link_of(&uri(query)), Some(Err(_))), "{query:?}");
        }
    }

    #[cfg(feature = "axum")]
    #[tokio::test]
    async fn the_extractor_reads_both_places_and_never_rejects() {
        use axum::extract::FromRequestParts as _;

        let raw = raw();
        let request = http::Request::builder()
            .uri(uri(&format!("token={raw}")))
            .header(AUTHORIZATION, "bearer garbage")
            .body(())
            .unwrap();
        let (mut parts, ()) = request.into_parts();
        let presented = Presented::from_request_parts(&mut parts, &())
            .await
            .unwrap();
        assert!(matches!(presented.bearer, Some(Err(_))));
        assert!(matches!(presented.link, Some(Ok(_))));

        let (mut parts, ()) = http::Request::new(()).into_parts();
        let presented = Presented::from_request_parts(&mut parts, &())
            .await
            .unwrap();
        assert!(presented.bearer.is_none() && presented.link.is_none());
    }
}
