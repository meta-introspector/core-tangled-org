//! the nom grammar for the query syntax

use nom::IResult;
use nom::Offset;
use nom::branch::alt;
use nom::bytes::complete::{take_till1, take_while1};
use nom::character::complete::{anychar, char, none_of};
use nom::combinator::{consumed, map, opt, recognize, success};
use nom::multi::{many0, separated_list1};
use nom::sequence::{preceded, terminated};

use crate::ast::Span;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RawClause<'a> {
    pub negated: bool,
    /// the full clause with the minus sign
    pub span: Span,
    /// the clause without the minus sign
    pub body: &'a str,
    pub kind: RawKind<'a>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RawKind<'a> {
    Word(&'a str),
    Phrase(String),
    Qualifier { key: &'a str, values: Vec<RawValue> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RawValue {
    pub text: String,
    pub quoted: bool,
    pub span: Span,
}

pub(crate) fn tokenize(input: &str) -> Vec<RawClause<'_>> {
    let mut out = Vec::new();
    let mut rest = input.trim_start();
    while !rest.is_empty() {
        let start = input.offset(rest);
        let (next, (negated, body, kind)) = match clause(rest) {
            Ok(ok) => ok,
            Err(_) => {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let (word, tail) = rest.split_at(end);
                (tail, (false, word, LexKind::Word(word)))
            }
        };
        let end = input.offset(next);
        out.push(RawClause {
            negated,
            span: Span::new(start, end),
            body,
            kind: kind.resolve(input),
        });
        rest = next.trim_start();
    }
    out
}

/// a token kind that keeps slices until tokenize calculates the spans
enum LexKind<'a> {
    Word(&'a str),
    Phrase(String),
    Qualifier {
        key: &'a str,
        values: Vec<(&'a str, String, bool)>,
    },
}

impl<'a> LexKind<'a> {
    fn resolve(self, input: &str) -> RawKind<'a> {
        match self {
            Self::Word(w) => RawKind::Word(w),
            Self::Phrase(p) => RawKind::Phrase(p),
            Self::Qualifier { key, values } => RawKind::Qualifier {
                key,
                values: values
                    .into_iter()
                    .map(|(raw, text, quoted)| {
                        let start = input.offset(raw);
                        RawValue {
                            text,
                            quoted,
                            span: Span::new(start, start + raw.len()),
                        }
                    })
                    .collect(),
            },
        }
    }
}

fn clause(i: &str) -> IResult<&str, (bool, &str, LexKind<'_>)> {
    alt((
        map(preceded(char('-'), consumed(term)), |(body, kind)| {
            (true, body, kind)
        }),
        map(consumed(term), |(body, kind)| (false, body, kind)),
    ))(i)
}

fn term(i: &str) -> IResult<&str, LexKind<'_>> {
    alt((
        map(phrase, LexKind::Phrase),
        qualifier,
        map(word, LexKind::Word),
    ))(i)
}

fn word(i: &str) -> IResult<&str, &str> {
    take_till1(char::is_whitespace)(i)
}

fn phrase(i: &str) -> IResult<&str, String> {
    let (i, _) = char('"')(i)?;
    let (i, chars) = many0(alt((
        preceded(char('\\'), anychar),
        none_of("\"\\"),
        char('\\'),
    )))(i)?;
    let (i, _) = opt(char('"'))(i)?;
    Ok((i, chars.into_iter().collect()))
}

fn key(i: &str) -> IResult<&str, &str> {
    take_while1(|c: char| c.is_ascii_alphabetic() || c == '_')(i)
}

fn qualifier(i: &str) -> IResult<&str, LexKind<'_>> {
    let (i, key) = terminated(key, char(':'))(i)?;
    let (i, values) = separated_list1(char(','), value)(i)?;
    Ok((i, LexKind::Qualifier { key, values }))
}

fn value(i: &str) -> IResult<&str, (&str, String, bool)> {
    alt((
        map(consumed(phrase), |(raw, text)| (raw, text, true)),
        map(
            take_till1(|c: char| c.is_whitespace() || c == ','),
            |raw: &str| (raw, raw.to_owned(), false),
        ),
        map(recognize(success(())), |raw: &str| {
            (raw, String::new(), false)
        }),
    ))(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(input: &str) -> Vec<(bool, RawKind<'_>)> {
        tokenize(input)
            .into_iter()
            .map(|c| (c.negated, c.kind))
            .collect()
    }

    fn val(text: &str, quoted: bool, start: usize, end: usize) -> RawValue {
        RawValue {
            text: text.to_owned(),
            quoted,
            span: Span::new(start, end),
        }
    }

    #[test]
    fn empty_and_blank_inputs_yield_nothing() {
        assert!(tokenize("").is_empty());
        assert!(tokenize("   \t\n ").is_empty());
    }

    #[test]
    fn words_split_on_whitespace() {
        assert_eq!(
            kinds("  kelp  barnacle\tsquid "),
            vec![
                (false, RawKind::Word("kelp")),
                (false, RawKind::Word("barnacle")),
                (false, RawKind::Word("squid")),
            ]
        );
    }

    #[test]
    fn spans_point_into_the_source() {
        let src = " kelp -is:open \"a b\"";
        let clauses = tokenize(src);
        let spans: Vec<&str> = clauses
            .iter()
            .map(|c| &src[c.span.start..c.span.end])
            .collect();
        assert_eq!(spans, vec!["kelp", "-is:open", "\"a b\""]);
        assert_eq!(clauses[1].body, "is:open");
    }

    #[test]
    fn phrases_unescape_and_tolerate_missing_close() {
        assert_eq!(
            kinds(r#""say \"hi\"" "back\\slash" "open ended"#),
            vec![
                (false, RawKind::Phrase("say \"hi\"".into())),
                (false, RawKind::Phrase("back\\slash".into())),
                (false, RawKind::Phrase("open ended".into())),
            ]
        );
        assert_eq!(
            kinds(r#""trail\"#),
            vec![(false, RawKind::Phrase("trail\\".into()))]
        );
        assert_eq!(
            kinds(r#""""#),
            vec![(false, RawKind::Phrase(String::new()))]
        );
    }

    #[test]
    fn qualifiers_split_values_on_commas() {
        let src = r#"label:bug,"good first issue",docs"#;
        assert_eq!(
            kinds(src),
            vec![(
                false,
                RawKind::Qualifier {
                    key: "label",
                    values: vec![
                        val("bug", false, 6, 9),
                        val("good first issue", true, 10, 28),
                        val("docs", false, 29, 33),
                    ],
                }
            )]
        );
    }

    #[test]
    fn qualifier_values_keep_colons() {
        assert_eq!(
            kinds("author:did:plc:abc"),
            vec![(
                false,
                RawKind::Qualifier {
                    key: "author",
                    values: vec![val("did:plc:abc", false, 7, 18)],
                }
            )]
        );
    }

    #[test]
    fn empty_value_slots_are_kept() {
        assert_eq!(
            kinds("label: label:a,,b label:a,"),
            vec![
                (
                    false,
                    RawKind::Qualifier {
                        key: "label",
                        values: vec![val("", false, 6, 6)],
                    }
                ),
                (
                    false,
                    RawKind::Qualifier {
                        key: "label",
                        values: vec![
                            val("a", false, 13, 14),
                            val("", false, 15, 15),
                            val("b", false, 16, 17),
                        ],
                    }
                ),
                (
                    false,
                    RawKind::Qualifier {
                        key: "label",
                        values: vec![val("a", false, 24, 25), val("", false, 26, 26)],
                    }
                ),
            ]
        );
    }

    #[test]
    fn negation_needs_an_attached_term() {
        assert_eq!(
            kinds("- -kelp -\"x y\" -is:open --dash"),
            vec![
                (false, RawKind::Word("-")),
                (true, RawKind::Word("kelp")),
                (true, RawKind::Phrase("x y".into())),
                (
                    true,
                    RawKind::Qualifier {
                        key: "is",
                        values: vec![val("open", false, 19, 23)],
                    }
                ),
                (true, RawKind::Word("-dash")),
            ]
        );
    }

    #[test]
    fn non_ident_prefixes_stay_words() {
        assert_eq!(
            kinds(":x 1:2 a-b:c"),
            vec![
                (false, RawKind::Word(":x")),
                (false, RawKind::Word("1:2")),
                (false, RawKind::Word("a-b:c")),
            ]
        );
    }

    #[test]
    fn multibyte_input_keeps_char_boundaries() {
        let src = "ñandú label:\"日本\" 🦑";
        let clauses = tokenize(src);
        for c in &clauses {
            assert!(src.is_char_boundary(c.span.start));
            assert!(src.is_char_boundary(c.span.end));
        }
        assert_eq!(clauses.len(), 3);
    }
}
