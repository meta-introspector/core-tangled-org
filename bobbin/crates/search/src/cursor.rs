use base32::Alphabet;
use jacquard_common::DefaultStr;
use jacquard_common::types::string::AtUri;
use thiserror::Error;

const OFFSET_TOKEN_LEN: usize = 8;
const KEY_PREFIX: char = 'k';
const KEY_TS_LEN: usize = 16;
const KEY_ALPHABET: Alphabet = Alphabet::Rfc4648Lower { padding: false };

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SearchOffset(u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum SearchOffsetError {
    #[error("malformed search cursor")]
    Malformed,
}

impl SearchOffset {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub fn encode_token(self) -> String {
        format!("{:0width$x}", self.0, width = OFFSET_TOKEN_LEN)
    }

    pub fn decode_token(token: &str) -> Result<Self, SearchOffsetError> {
        if token.len() != OFFSET_TOKEN_LEN || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(SearchOffsetError::Malformed);
        }
        u32::from_str_radix(token, 16)
            .map(Self)
            .map_err(|_| SearchOffsetError::Malformed)
    }
}

/// the sort position of the last hit in created order
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchKey {
    pub created_at: i64,
    pub uri: AtUri<DefaultStr>,
}

impl SearchKey {
    pub fn encode_token(&self) -> String {
        format!(
            "{KEY_PREFIX}{:0width$x}{}",
            self.created_at as u64,
            base32::encode(KEY_ALPHABET, self.uri.as_bytes()),
            width = KEY_TS_LEN
        )
    }

    pub fn decode_token(token: &str) -> Result<Self, SearchOffsetError> {
        let body = token
            .strip_prefix(KEY_PREFIX)
            .ok_or(SearchOffsetError::Malformed)?;
        if body.len() <= KEY_TS_LEN || !body.is_char_boundary(KEY_TS_LEN) {
            return Err(SearchOffsetError::Malformed);
        }
        let (ts, uri) = body.split_at(KEY_TS_LEN);
        if !ts.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(SearchOffsetError::Malformed);
        }
        let created_at =
            u64::from_str_radix(ts, 16).map_err(|_| SearchOffsetError::Malformed)? as i64;
        let uri = base32::decode(KEY_ALPHABET, uri)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or(SearchOffsetError::Malformed)?;
        let uri = AtUri::new_owned(uri).map_err(|_| SearchOffsetError::Malformed)?;
        Ok(Self { created_at, uri })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SearchCursor {
    Start,
    /// an absolute position for numbered pages
    At(SearchOffset),
    /// the position after this key in created order
    After(SearchKey),
}

impl SearchCursor {
    pub fn from_token(raw: Option<&str>) -> Result<Self, SearchOffsetError> {
        match raw {
            None => Ok(Self::Start),
            Some(t) if t.starts_with(KEY_PREFIX) => SearchKey::decode_token(t).map(Self::After),
            Some(t) => SearchOffset::decode_token(t).map(Self::At),
        }
    }

    pub fn encode_token(&self) -> Option<String> {
        match self {
            Self::Start => None,
            Self::At(o) => Some(o.encode_token()),
            Self::After(k) => Some(k.encode_token()),
        }
    }

    pub(crate) fn offset(&self) -> u32 {
        match self {
            Self::At(o) => o.raw(),
            Self::Start | Self::After(_) => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::at;

    #[test]
    fn offset_token_round_trips() {
        let off = SearchOffset::new(0xc0fe);
        let token = off.encode_token();
        assert_eq!(token.len(), OFFSET_TOKEN_LEN);
        assert_eq!(SearchOffset::decode_token(&token).unwrap(), off);
        assert_eq!(
            SearchCursor::from_token(Some(&token)).unwrap(),
            SearchCursor::At(off)
        );
    }

    #[test]
    fn key_token_round_trips_including_negative_times() {
        for created_at in [0, 1_767_225_600, -42] {
            let key = SearchKey {
                created_at,
                uri: at("at://did:plc:squid/org.tangled.track.ticket/3lkelp"),
            };
            let token = key.encode_token();
            assert_eq!(
                SearchCursor::from_token(Some(&token)).unwrap(),
                SearchCursor::After(key)
            );
        }
    }

    #[test]
    fn offset_decode_rejects_malformed() {
        let bad = ["", "deadbeef0", "no-hex!!", "zzzzzzzz", "1234567"];
        for s in bad {
            assert!(matches!(
                SearchOffset::decode_token(s),
                Err(SearchOffsetError::Malformed),
            ));
        }
    }

    #[test]
    fn key_decode_rejects_malformed() {
        let not_a_uri = format!("k0000000000000000{}", base32::encode(KEY_ALPHABET, b"zzz"));
        let bad = [
            "k",
            "k0000000000000000",
            "kzzzzzzzzzzzzzzzzabc",
            "k00000000000000001!",
            "k0000000000000000ñ",
            &not_a_uri,
        ];
        for s in bad {
            assert!(matches!(
                SearchCursor::from_token(Some(s)),
                Err(SearchOffsetError::Malformed),
            ));
        }
    }
}
