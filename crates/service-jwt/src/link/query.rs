use http::Uri;
use sha2::{Digest as _, Sha256};
use url::form_urlencoded;

use crate::names::LINK_PARAM;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("a `;` splits a query in some parsers and not in others")]
    Semicolon,
    #[error("a pair has no name")]
    EmptyName,
    #[error("an empty pair")]
    EmptyPair,
    #[error("a `%` without two hex digits after it")]
    BadEscape,
    #[error("a name or value isn't utf-8")]
    NotUtf8,
    #[error("byte {0:#04x} isn't allowed raw in a query")]
    RawByte(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canonical {
    query: String,
    hash: [u8; 32],
    pairs: usize,
}

impl Canonical {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn hash(&self) -> &[u8; 32] {
        &self.hash
    }

    pub fn pairs(&self) -> usize {
        self.pairs
    }

    /// callers must reject empty names because `open` refuses `=v`
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut pairs: Vec<_> = pairs
            .into_iter()
            .filter(|(name, _)| name != LINK_PARAM)
            .collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let query = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(&pairs)
            .finish();
        Self {
            hash: Sha256::digest(query.as_bytes()).into(),
            query,
            pairs: pairs.len(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    token: String,
    canonical: Canonical,
}

impl Pinned {
    pub fn bearer(token: &str) -> Self {
        Self {
            token: token.to_owned(),
            canonical: Canonical::from_pairs([]),
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn canonical(&self) -> &Canonical {
        &self.canonical
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    Absent,
    /// replace the request uri with `uri`, even if `pinned` is `None` or bad
    Carried {
        uri: Uri,
        pinned: Option<Pinned>,
    },
}

pub fn canonical(raw: &str) -> Result<Canonical, Refused> {
    strict(raw).map(Canonical::from_pairs)
}

pub fn open(uri: &Uri) -> Opened {
    let Some(raw) = uri.query() else {
        return Opened::Absent;
    };
    match strict(raw) {
        Ok(pairs) => {
            let mut tokens = pairs.iter().filter(|(name, _)| name == LINK_PARAM);
            let (Some((_, first)), second) = (tokens.next(), tokens.next()) else {
                return Opened::Absent;
            };
            let token = second.is_none().then(|| first.clone());
            let canonical = Canonical::from_pairs(pairs);
            match with_query(uri, &canonical.query) {
                Some(uri) => Opened::Carried {
                    uri,
                    pinned: token.map(|token| Pinned { token, canonical }),
                },
                None => without_token(uri, raw),
            }
        }
        Err(_) if names_token(raw) => without_token(uri, raw),
        Err(_) => Opened::Absent,
    }
}

fn without_token(uri: &Uri, raw: &str) -> Opened {
    let kept = raw
        .split('&')
        .filter(|segment| !names_token(segment))
        .collect::<Vec<_>>()
        .join("&");
    let uri = with_query(uri, &kept)
        .or_else(|| with_query(uri, ""))
        .expect("the path of a uri is a path");
    Opened::Carried { uri, pinned: None }
}

fn with_query(uri: &Uri, query: &str) -> Option<Uri> {
    let path = uri.path();
    let path_and_query = match query.is_empty() {
        true => path.to_owned(),
        false => format!("{path}?{query}"),
    };
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(path_and_query.parse().ok()?);
    Uri::from_parts(parts).ok()
}

fn names_token(raw: &str) -> bool {
    form_urlencoded::parse(raw.as_bytes()).any(|(name, _)| name == LINK_PARAM)
}

fn strict(raw: &str) -> Result<Vec<(String, String)>, Refused> {
    if let Some(&byte) = raw.as_bytes().iter().find(|&&byte| !raw_byte(byte)) {
        return Err(match byte {
            b';' => Refused::Semicolon,
            byte => Refused::RawByte(byte),
        });
    }
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    raw.split('&')
        .map(|segment| {
            let (name, value) = segment.split_once('=').unwrap_or((segment, ""));
            match (segment.is_empty(), name.is_empty()) {
                (true, _) => Err(Refused::EmptyPair),
                (_, true) => Err(Refused::EmptyName),
                _ => Ok((decode(name)?, decode(value)?)),
            }
        })
        .collect()
}

/// rfc 3986 query bytes minus `;`
fn raw_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,=:@/?%".contains(&byte)
}

fn decode(text: &str) -> Result<String, Refused> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let high = rest.next().and_then(hex);
                let low = rest.next().and_then(hex);
                match (high, low) {
                    (Some(high), Some(low)) => (high << 4) | low,
                    _ => return Err(Refused::BadEscape),
                }
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).map_err(|_| Refused::NotUtf8)
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit).to_digit(16).map(|digit| digit as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::select;
    use sha2::Sha256;
    use std::collections::{BTreeMap, VecDeque};

    type Pairs = Vec<(String, String)>;

    fn lenient(query: &str) -> Pairs {
        form_urlencoded::parse(query.as_bytes())
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect()
    }

    fn handler_view(mut pairs: Pairs) -> Pairs {
        pairs.retain(|(name, _)| name != "token");
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    }

    fn pairs(raw: &[(&str, &str)]) -> Pairs {
        raw.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    fn canon(query: &str) -> Canonical {
        canonical(query).unwrap_or_else(|e| panic!("{query:?} was refused: {e}"))
    }

    #[test]
    fn spellings_of_one_query_canonicalize_alike() {
        let same: &[&[&str]] = &[
            &["a=b+c", "a=b%20c"],
            &["a=A", "a=%41", "a=%41"],
            &["a=%2f", "a=%2F", "a=/"],
            &["flag", "flag="],
            &["b=1&a=2", "a=2&b=1", "%61=2&b=1"],
            &[
                "a=1&token=zzz",
                "a=1",
                "token=x&a=1&%74oken=y",
                "t%6Fken&a=1",
            ],
            &["", "token=x"],
            &["x=1&y=2&x=3", "y=2&x=1&x=3", "x=1&x=3&y=2"],
        ];
        for group in same {
            let first = canon(group[0]);
            for other in &group[1..] {
                assert_eq!(canon(other), first, "{other:?} vs {:?}", group[0]);
            }
        }
    }

    #[test]
    fn different_queries_canonicalize_apart() {
        let apart = [
            ("x=1&x=2", "x=2&x=1"),
            ("ref=", ""),
            ("a=+", "a=%2B"),
            ("a=b", "a=B"),
            ("a=1", "a=1&a="),
            ("a", "b"),
            ("a=1&b=2", "a=1%26b=2"),
            ("a=b=c", "a=b%3Dc&a"),
        ];
        for (left, right) in apart {
            assert_ne!(canon(left).hash, canon(right).hash, "{left:?} vs {right:?}");
        }
    }

    #[test]
    fn what_cant_round_trip_is_refused() {
        let refused = [
            ("a=1;b=2", Refused::Semicolon),
            (";", Refused::Semicolon),
            ("=x", Refused::EmptyName),
            ("a=1&&b=2", Refused::EmptyPair),
            ("&a=1", Refused::EmptyPair),
            ("a=1&", Refused::EmptyPair),
            ("a=%zz", Refused::BadEscape),
            ("a=%2", Refused::BadEscape),
            ("a=%", Refused::BadEscape),
            ("%=1", Refused::BadEscape),
            ("a=%ff", Refused::NotUtf8),
            ("%c3=1", Refused::NotUtf8),
            ("a=%c3%28", Refused::NotUtf8),
            ("a= b", Refused::RawByte(b' ')),
            ("a=\"", Refused::RawByte(b'"')),
            ("a[]=1", Refused::RawByte(b'[')),
            ("a=#frag", Refused::RawByte(b'#')),
            ("a=\u{e9}", Refused::RawByte(0xc3)),
            ("a=\x7f", Refused::RawByte(0x7f)),
            ("a=\\", Refused::RawByte(b'\\')),
        ];
        for (query, why) in refused {
            assert_eq!(canonical(query), Err(why), "{query:?}");
        }
    }

    #[test]
    fn a_refusal_isnt_hidden_by_a_token() {
        assert_eq!(canonical("token=x;a=1"), Err(Refused::Semicolon));
        assert_eq!(canonical("a=%zz&token=x"), Err(Refused::BadEscape));
    }

    #[test]
    fn a_query_is_read_the_way_a_handler_reads_the_canonical_one() {
        let c = canon("b=2&a=%41&a=+&%74oken=x&flag");
        assert_eq!(c.query, "a=A&a=+&b=2&flag=");
        assert_eq!(c.pairs, 4);
        assert_eq!(c.hash, <[u8; 32]>::from(Sha256::digest(c.query.as_bytes())));
        assert_eq!(canonical(&c.query), Ok(c));
    }

    #[test]
    fn pairs_are_canonicalized_without_the_token() {
        let c = Canonical::from_pairs(pairs(&[("b", "2"), ("token", "x"), ("a", "1 2")]));
        assert_eq!(c.query, "a=1+2&b=2");
        assert_eq!(c.pairs, 2);
    }

    fn uri(query: &str) -> Uri {
        format!("https://knot.example/xrpc/a.b.c?{query}")
            .parse()
            .unwrap()
    }

    fn carried(query: &str) -> (Uri, Option<Pinned>) {
        match open(&uri(query)) {
            Opened::Carried { uri, pinned } => (uri, pinned),
            Opened::Absent => panic!("{query:?} carries a token"),
        }
    }

    #[test]
    fn a_query_without_a_token_is_left_alone() {
        for query in ["", "a=1", "a=1;b=2", "a=%zz", "tokens=1&mytoken=2", "=x"] {
            assert_eq!(open(&uri(query)), Opened::Absent, "{query:?}");
        }
        assert_eq!(open(&"/xrpc/a.b.c".parse().unwrap()), Opened::Absent);
    }

    #[test]
    fn a_token_is_taken_out_and_the_rest_comes_back_canonical() {
        let canonical = canon("a=1&b=2");
        let (rewritten, pinned) = carried("b=2&token=abc&a=%31");
        assert_eq!(rewritten, "https://knot.example/xrpc/a.b.c?a=1&b=2");
        assert_eq!(
            pinned,
            Some(Pinned {
                token: "abc".into(),
                canonical
            })
        );
    }

    #[test]
    fn a_token_alone_leaves_a_uri_with_no_query() {
        let (rewritten, pinned) = carried("token=abc");
        assert_eq!(rewritten, "https://knot.example/xrpc/a.b.c");
        assert_eq!(pinned.unwrap().canonical().query(), "");
        let relative: Uri = "/xrpc/a.b.c?token=t".parse().unwrap();
        let Opened::Carried { uri, .. } = open(&relative) else {
            panic!("a token was in the query");
        };
        assert_eq!(uri, "/xrpc/a.b.c");
    }

    #[test]
    fn two_tokens_pin_nothing_but_are_still_taken_out() {
        let (rewritten, pinned) = carried("token=a&x=1&t%6Fken=b");
        assert_eq!(
            (rewritten, pinned),
            ("https://knot.example/xrpc/a.b.c?x=1".parse().unwrap(), None)
        );
    }

    #[test]
    fn a_refused_query_pins_nothing_and_loses_only_its_token() {
        let (rewritten, pinned) = carried("a=1;b&token=abc&c=%zz&t%6Fken=d&e");
        assert_eq!(rewritten, "https://knot.example/xrpc/a.b.c?a=1;b&c=%zz&e");
        assert_eq!(pinned, None);
        let (rewritten, pinned) = carried("token=abc&a=1;b");
        assert_eq!(rewritten, "https://knot.example/xrpc/a.b.c?a=1;b");
        assert_eq!(pinned, None);
        let (rewritten, _) = carried("token=abc;x");
        assert_eq!(rewritten, "https://knot.example/xrpc/a.b.c");
    }

    const NAMES: &[&str] = &["a", "b", "token", "c d", "\u{e9}", "a&b", "x=y", "%", "+"];
    const GLYPHS: &[char] = &[
        'a',
        'Z',
        '0',
        '-',
        '.',
        '_',
        '~',
        '*',
        ' ',
        '+',
        '&',
        '=',
        '%',
        ';',
        '#',
        '\u{e9}',
        '\u{1f980}',
        '\0',
        '/',
        '?',
        '"',
        '[',
        '!',
        '\'',
        '\u{7f}',
    ];
    const PIECES: &[&str] = &[
        "a", "b", "token", "t%6Fken", "%74oken", "=", "&", "&&", ";", "%41", "%zz", "%2", "%",
        "%ff", "%c3%a9", "\u{e9}", "+", "%20", " ", "#", "x=1", "y", "%2B", "%3b", "/", "?",
        "\x7f", "[", "%00", "token=", "a=", "=x", "%c3", "%28",
    ];

    fn text() -> impl Strategy<Value = String> {
        vec(select(GLYPHS), 0..6).prop_map(|chars| chars.into_iter().collect())
    }

    fn some_pairs() -> impl Strategy<Value = Pairs> {
        let name = prop_oneof![
            select(NAMES).prop_map(str::to_owned),
            vec(select(GLYPHS), 1..6).prop_map(|chars| chars.into_iter().collect()),
        ];
        vec((name, text()), 0..8)
    }

    struct Coins(Vec<u8>, usize);

    impl Coins {
        fn next(&mut self) -> u8 {
            self.1 += 1;
            self.0[self.1 % self.0.len()]
        }
    }

    fn spell(text: &str, coins: &mut Coins, out: &mut String) {
        for byte in text.bytes() {
            let coin = coins.next();
            let hex = match coin % 2 {
                0 => format!("%{byte:02X}"),
                _ => format!("%{byte:02x}"),
            };
            match byte {
                b' ' if coin.is_multiple_of(3) => out.push('+'),
                b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'.'
                | b'_'
                | b'~'
                | b'*'
                | b'!'
                | b'$'
                | b'\''
                | b'('
                | b')'
                | b','
                | b':'
                | b'@'
                | b'/'
                | b'?'
                    if !coin.is_multiple_of(3) =>
                {
                    out.push(byte as char)
                }
                _ => out.push_str(&hex),
            }
        }
    }

    fn spelled(pairs: &Pairs, coins: &mut Coins) -> String {
        let mut queues: BTreeMap<&str, VecDeque<&str>> = BTreeMap::new();
        for (name, value) in pairs {
            queues.entry(name).or_default().push_back(value);
        }
        let mut segments = Vec::new();
        while !queues.is_empty() {
            let name = *queues
                .keys()
                .nth(usize::from(coins.next()) % queues.len())
                .unwrap();
            let queue = queues.get_mut(name).unwrap();
            let value = queue.pop_front().unwrap();
            if queue.is_empty() {
                queues.remove(name);
            }
            let mut segment = String::new();
            spell(name, coins, &mut segment);
            if !value.is_empty() || coins.next().is_multiple_of(2) {
                segment.push('=');
                spell(value, coins, &mut segment);
            }
            segments.push(segment);
        }
        segments.join("&")
    }

    fn request(raw: &str) -> Option<Uri> {
        format!("/xrpc/m?{raw}").parse().ok()
    }

    #[derive(Debug, Clone, Copy)]
    enum Mutation {
        Respell,
        SwapRepeatedValues,
        AddPair,
        DropPair,
        ChangeValue,
    }

    const MUTATIONS: &[Mutation] = &[
        Mutation::Respell,
        Mutation::SwapRepeatedValues,
        Mutation::AddPair,
        Mutation::DropPair,
        Mutation::ChangeValue,
    ];

    fn mutate(pairs: &Pairs, mutation: Mutation, picks: &[u8]) -> Pairs {
        let at = |pick: u8| usize::from(pick) % pairs.len().max(1);
        let mut out = pairs.clone();
        match mutation {
            Mutation::Respell => {}
            Mutation::SwapRepeatedValues => {
                let (i, j) = (at(picks[0]), at(picks[1]));
                if !pairs.is_empty() && pairs[i].0 == pairs[j].0 {
                    let value = out[i].1.clone();
                    out[i].1 = std::mem::replace(&mut out[j].1, value);
                }
            }
            Mutation::AddPair => {
                let name = NAMES[usize::from(picks[1]) % NAMES.len()];
                out.insert(at(picks[0]), (name.into(), "1".into()));
            }
            Mutation::DropPair if !pairs.is_empty() => {
                out.remove(at(picks[0]));
            }
            Mutation::ChangeValue if !pairs.is_empty() => out[at(picks[0])].1.push('x'),
            _ => {}
        }
        out
    }

    fn raw() -> impl Strategy<Value = String> {
        prop_oneof![
            vec(select(PIECES), 0..12).prop_map(|pieces| pieces.concat()),
            "[ -~]{0,30}",
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2_000))]

        #[test]
        fn every_spelling_of_a_query_canonicalizes_to_the_same_bytes(
            pairs in some_pairs(),
            left in vec(any::<u8>(), 1..64),
            right in vec(any::<u8>(), 1..64),
        ) {
            let want = Canonical::from_pairs(pairs.clone());
            for coins in [left, right] {
                let query = spelled(&pairs, &mut Coins(coins, 0));
                prop_assert_eq!(canonical(&query), Ok(want.clone()), "spelled {:?}", query);
            }
        }

        #[test]
        fn the_canonical_bytes_read_back_as_the_pairs_they_came_from(pairs in some_pairs()) {
            let c = Canonical::from_pairs(pairs.clone());
            prop_assert_eq!(lenient(&c.query), handler_view(pairs));
        }

        #[test]
        fn what_is_accepted_reads_the_same_before_and_after_the_rewrite(raw in raw()) {
            if let Ok(c) = canonical(&raw) {
                prop_assert_eq!(lenient(&c.query), handler_view(lenient(&raw)));
                prop_assert_eq!(c.pairs, lenient(&c.query).len());
                prop_assert_eq!(c.hash, <[u8; 32]>::from(Sha256::digest(c.query.as_bytes())));
                prop_assert_eq!(canonical(&c.query), Ok(c));
            }
        }

        #[test]
        fn a_handler_never_sees_the_token_and_reads_nothing_else_differently(raw in raw()) {
            let Some(request) = request(&raw) else { return Ok(()) };
            let raw = request.query().unwrap_or("");
            let seen = lenient(raw);
            let tokens: Vec<&String> = seen
                .iter()
                .filter(|(name, _)| name == "token")
                .map(|(_, value)| value)
                .collect();
            match open(&request) {
                Opened::Absent => prop_assert!(tokens.is_empty()),
                Opened::Carried { uri, pinned } => {
                    prop_assert!(!tokens.is_empty());
                    prop_assert_eq!(uri.path(), request.path());
                    let query = uri.query().unwrap_or("");
                    let after = lenient(query);
                    prop_assert!(after.iter().all(|(name, _)| name != "token"));
                    match canonical(raw) {
                        Ok(c) => {
                            prop_assert_eq!(query, c.query.as_str());
                            let one = (tokens.len() == 1).then(|| Pinned {
                                token: tokens[0].clone(),
                                canonical: c,
                            });
                            prop_assert_eq!(pinned, one);
                        }
                        Err(_) => {
                            let kept: Pairs =
                                seen.iter().filter(|(name, _)| name != "token").cloned().collect();
                            prop_assert_eq!(after, kept);
                            prop_assert_eq!(pinned, None);
                        }
                    }
                }
            }
        }

        #[test]
        fn a_pin_is_always_for_the_query_the_handler_is_given(raw in raw()) {
            let Some(request) = request(&raw) else { return Ok(()) };
            if let Opened::Carried { uri, pinned: Some(pinned) } = open(&request) {
                prop_assert_eq!(uri.query().unwrap_or(""), pinned.canonical().query());
                prop_assert_eq!(
                    pinned.canonical().hash(),
                    &<[u8; 32]>::from(Sha256::digest(pinned.canonical().query().as_bytes()))
                );
            }
        }

        #[test]
        fn two_queries_share_a_hash_exactly_when_a_handler_reads_them_alike(
            pairs in some_pairs(),
            mutation in select(MUTATIONS),
            picks in vec(any::<u8>(), 2..4),
            left in vec(any::<u8>(), 1..64),
            right in vec(any::<u8>(), 1..64),
        ) {
            let other = mutate(&pairs, mutation, &picks);
            let left = spelled(&pairs, &mut Coins(left, 0));
            let right = spelled(&other, &mut Coins(right, 0));
            let (left_c, right_c) = (canon(&left), canon(&right));
            prop_assert_eq!(
                left_c.hash == right_c.hash,
                handler_view(lenient(&left)) == handler_view(lenient(&right)),
                "{:?} vs {:?}", left, right
            );
        }
    }
}
