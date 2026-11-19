use serde_json::Value;

use crate::token::Token;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error("token type {typ:?} isn't the expected one")]
    UnexpectedType { typ: String },
    #[error("audience mismatch: token addressed {actual}, expected {expected}")]
    AudienceMismatch { expected: String, actual: String },
    #[error("service id mismatch: token addressed {actual}, allowed {allowed:?}")]
    ServiceMismatch {
        allowed: Vec<String>,
        actual: String,
    },
    #[error("token expired at {exp}, now {now}")]
    Expired { exp: i64, now: i64 },
    #[error("token issued in future: iat {iat}, now {now}")]
    IssuedInFuture { iat: i64, now: i64 },
    #[error("token expires at {exp}, before its issue at {iat}")]
    ExpiresBeforeIssued { exp: i64, iat: i64 },
    #[error("token lifetime is too long: iat {iat}, exp {exp}, limit {max}s")]
    LifetimeTooLong { exp: i64, iat: i64, max: u64 },
    #[error("method binding mismatch: token bound to {actual:?}, expected {expected:?}")]
    MethodMismatch {
        expected: Option<String>,
        actual: Option<String>,
    },
    #[error("token has no jti, refusing it without replay protection")]
    MissingJti,
    #[error("claim {name} isn't what was expected")]
    Bound { name: String },
}

#[derive(Clone, Copy)]
pub enum Audience<'a> {
    /// plain `did` always passes. empty `services` allows any `#fragment`
    Exact {
        did: &'a str,
        services: &'a [&'a str],
    },
    Matches(&'a (dyn Fn(&str) -> bool + Sync)),
    Skip,
}

#[derive(Clone, Copy)]
pub enum MethodRule<'a> {
    Is(&'a str),
    AnyPresent,
    Ignored,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JtiRule {
    Required,
    Ignored,
}

#[derive(Clone, Copy)]
pub enum Expect<'a> {
    Equals(&'a str),
    Contains(&'a str),
    EqualsIfPresent(&'a str),
    Absent,
}

/// knot2's rules by default: dead `skew_secs` after exp, never issued ahead by more, never over 300s
#[derive(Clone, Copy)]
pub struct Checks<'a> {
    pub typ: Option<&'a str>,
    pub audience: Audience<'a>,
    pub skew_secs: u64,
    /// false skips the `exp < iat` check too
    pub iat_not_future: bool,
    pub max_lifetime_secs: Option<u64>,
    pub method: MethodRule<'a>,
    pub jti: JtiRule,
    pub bound: &'a [(&'a str, Expect<'a>)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passed<'t> {
    pub jti: Option<&'t str>,
    /// `exp + skew_secs`. keep `jti` this long or it replays during skew
    pub retain_until: i64,
}

impl<'a> Checks<'a> {
    pub fn new(audience: Audience<'a>, method: MethodRule<'a>) -> Self {
        Self {
            typ: Some("JWT"),
            audience,
            skew_secs: 60,
            iat_not_future: true,
            max_lifetime_secs: Some(300),
            method,
            jti: JtiRule::Ignored,
            bound: &[],
        }
    }

    pub fn check<'t>(&self, token: &'t Token, now: i64) -> Result<Passed<'t>, CheckError> {
        let claims = token.unverified();
        let skew = i64::try_from(self.skew_secs).unwrap_or(i64::MAX);

        let typ = token.header().typ.as_str();
        if self.typ.is_some_and(|want| !typ.eq_ignore_ascii_case(want)) {
            return Err(CheckError::UnexpectedType {
                typ: typ.to_owned(),
            });
        }

        self.check_audience(&claims.aud)?;

        let retain_until = claims.exp.saturating_add(skew);
        if retain_until <= now {
            return Err(CheckError::Expired {
                exp: claims.exp,
                now,
            });
        }

        if self.iat_not_future {
            if claims.iat.saturating_sub(skew) > now {
                return Err(CheckError::IssuedInFuture {
                    iat: claims.iat,
                    now,
                });
            }
            if claims.exp < claims.iat {
                return Err(CheckError::ExpiresBeforeIssued {
                    exp: claims.exp,
                    iat: claims.iat,
                });
            }
        }

        let (exp, iat) = (claims.exp, claims.iat);
        if let Some(max) = self.max_lifetime_secs
            && exp.saturating_sub(iat) > i64::try_from(max).unwrap_or(i64::MAX)
        {
            return Err(CheckError::LifetimeTooLong { exp, iat, max });
        }

        self.check_method(claims.lxm.as_deref())?;

        if self.jti == JtiRule::Required && claims.jti.is_none() {
            return Err(CheckError::MissingJti);
        }

        for (name, expect) in self.bound {
            if !expect.met(token.bound(name)) {
                return Err(CheckError::Bound {
                    name: (*name).to_owned(),
                });
            }
        }

        Ok(Passed {
            jti: claims.jti.as_deref(),
            retain_until,
        })
    }

    fn check_audience(&self, aud: &str) -> Result<(), CheckError> {
        match self.audience {
            Audience::Skip => Ok(()),
            Audience::Matches(matches) if matches(aud) => Ok(()),
            Audience::Matches(_) => Err(CheckError::AudienceMismatch {
                expected: "an audience the service accepts".to_owned(),
                actual: aud.to_owned(),
            }),
            Audience::Exact { did, services } => {
                let (audience, service) = match aud.split_once('#') {
                    Some((audience, service)) => (audience, Some(service)),
                    None => (aud, None),
                };
                if audience != did {
                    return Err(CheckError::AudienceMismatch {
                        expected: did.to_owned(),
                        actual: aud.to_owned(),
                    });
                }
                match service {
                    Some(service) if !services.is_empty() && !services.contains(&service) => {
                        Err(CheckError::ServiceMismatch {
                            allowed: services.iter().map(|s| (*s).to_owned()).collect(),
                            actual: aud.to_owned(),
                        })
                    }
                    _ => Ok(()),
                }
            }
        }
    }

    fn check_method(&self, lxm: Option<&str>) -> Result<(), CheckError> {
        let (expected, ok) = match self.method {
            MethodRule::Ignored => return Ok(()),
            MethodRule::AnyPresent => (None, lxm.is_some()),
            MethodRule::Is(want) => (Some(want), lxm == Some(want)),
        };
        ok.then_some(()).ok_or_else(|| CheckError::MethodMismatch {
            expected: expected.map(str::to_owned),
            actual: lxm.map(str::to_owned),
        })
    }
}

impl Expect<'_> {
    fn met(&self, claim: Option<&Value>) -> bool {
        match (self, claim) {
            (Expect::Absent, claim) => claim.is_none(),
            (Expect::EqualsIfPresent(_), None) => true,
            (Expect::Equals(want) | Expect::EqualsIfPresent(want), Some(claim)) => {
                claim.as_str() == Some(want)
            }
            (Expect::Contains(want), Some(Value::Array(list))) => {
                let names: Option<Vec<&str>> = list.iter().map(Value::as_str).collect();
                names.is_some_and(|names| names.contains(want))
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign;
    use k256::ecdsa::SigningKey;
    use serde_json::{Value, json};

    const KNOT: &str = "did:web:nel.pet";
    const SQUID: &str = "did:plc:squid";
    const METHOD: &str = "org.tangled.repo.listCollaborators";

    // axum handlers hold these across awaits
    const _: fn() = || {
        fn send_and_sync<T: Send + Sync>() {}
        send_and_sync::<Checks<'static>>();
    };

    fn token(typ: &str, claims: Value) -> Token {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        Token::parse(&sign(&key, typ, &claims)).unwrap()
    }

    fn claims(aud: &str, iat: i64, exp: i64) -> Value {
        json!({ "iss": SQUID, "aud": aud, "iat": iat, "exp": exp, "lxm": METHOD })
    }

    fn default_checks() -> Checks<'static> {
        Checks::new(
            Audience::Exact {
                did: KNOT,
                services: &[],
            },
            MethodRule::Is(METHOD),
        )
    }

    struct Case {
        name: &'static str,
        claims: fn() -> Value,
        now: i64,
        expect: fn(&Result<(), CheckError>) -> bool,
    }

    const CASES: &[Case] = &[
        Case {
            name: "a well formed token",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| r.is_ok(),
        },
        Case {
            name: "expired past the skew window",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 1_100,
            expect: |r| {
                matches!(
                    r,
                    Err(CheckError::Expired {
                        exp: 1_000,
                        now: 1_100
                    })
                )
            },
        },
        Case {
            name: "within the skew window past exp",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 1_030,
            expect: |r| r.is_ok(),
        },
        Case {
            name: "addressed to another knot",
            claims: || json!({ "iss": SQUID, "aud": "did:web:oyster.cafe", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| matches!(r, Err(CheckError::AudienceMismatch { .. })),
        },
        Case {
            name: "bound to another method",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": "org.tangled.repo.deleteRepo" }),
            now: 900,
            expect: |r| {
                matches!(
                    r,
                    Err(CheckError::MethodMismatch {
                        actual: Some(_),
                        ..
                    })
                )
            },
        },
        Case {
            name: "has no method binding",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940 }),
            now: 900,
            expect: |r| matches!(r, Err(CheckError::MethodMismatch { actual: None, .. })),
        },
        Case {
            name: "issued in the future",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 2_001, "iat": 2_000, "lxm": METHOD }),
            now: 900,
            expect: |r| {
                matches!(
                    r,
                    Err(CheckError::IssuedInFuture {
                        iat: 2_000,
                        now: 900
                    })
                )
            },
        },
        Case {
            name: "issued within the skew of now",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 960, "lxm": METHOD }),
            now: 900,
            expect: |r| r.is_ok(),
        },
        Case {
            name: "lifetime exceeds the limit",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_400, "iat": 1_000, "lxm": METHOD }),
            now: 1_000,
            expect: |r| {
                matches!(
                    r,
                    Err(CheckError::LifetimeTooLong {
                        exp: 1_400,
                        iat: 1_000,
                        max: 300
                    })
                )
            },
        },
        Case {
            name: "lifetime at the limit",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_300, "iat": 1_000, "lxm": METHOD }),
            now: 1_000,
            expect: |r| r.is_ok(),
        },
        Case {
            name: "expires before it was issued",
            claims: || json!({ "iss": SQUID, "aud": KNOT, "exp": 1_040, "iat": 1_050, "lxm": METHOD }),
            now: 1_000,
            expect: |r| {
                matches!(
                    r,
                    Err(CheckError::ExpiresBeforeIssued {
                        exp: 1_040,
                        iat: 1_050
                    })
                )
            },
        },
        Case {
            name: "a service reference matches on the DID alone",
            claims: || json!({ "iss": SQUID, "aud": "did:web:nel.pet#tangled_knot", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| r.is_ok(),
        },
        Case {
            name: "a fragment on another knot's DID",
            claims: || json!({ "iss": SQUID, "aud": "did:web:oyster.cafe#tangled_knot", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| matches!(r, Err(CheckError::AudienceMismatch { .. })),
        },
    ];

    #[test]
    fn the_default_checks_the_audience_window_and_method_binding() {
        for case in CASES {
            let token = token("JWT", (case.claims)());
            let result = default_checks().check(&token, case.now).map(drop);
            assert!(
                (case.expect)(&result),
                "case {:?} got {result:?}",
                case.name
            );
        }
    }

    #[test]
    fn the_type_has_to_be_jwt_in_any_case() {
        let checks = default_checks();
        assert!(
            checks
                .check(&token("jwt", claims(KNOT, 940, 1_000)), 900)
                .is_ok()
        );
        assert_eq!(
            checks
                .check(&token("tangled-link+jwt", claims(KNOT, 940, 1_000)), 900)
                .unwrap_err(),
            CheckError::UnexpectedType {
                typ: "tangled-link+jwt".into()
            }
        );
    }

    #[test]
    fn a_type_left_unchecked_takes_any() {
        let checks = Checks {
            typ: None,
            ..default_checks()
        };
        assert!(
            checks
                .check(&token("whatever", claims(KNOT, 940, 1_000)), 900)
                .is_ok()
        );
    }

    #[test]
    fn the_audience_can_be_matched_by_the_caller() {
        let loose = |aud: &str| aud.eq_ignore_ascii_case(KNOT);
        let checks = Checks {
            audience: Audience::Matches(&loose),
            ..default_checks()
        };
        assert!(
            checks
                .check(&token("JWT", claims("did:web:NEL.PET", 940, 1_000)), 900)
                .is_ok()
        );
        assert!(
            checks
                .check(
                    &token("JWT", claims("did:web:oyster.cafe", 940, 1_000)),
                    900
                )
                .is_err()
        );
    }

    #[test]
    fn a_skipped_audience_takes_any() {
        let checks = Checks {
            audience: Audience::Skip,
            ..default_checks()
        };
        assert!(
            checks
                .check(
                    &token("JWT", claims("did:web:oyster.cafe", 940, 1_000)),
                    900
                )
                .is_ok()
        );
    }

    #[test]
    fn a_service_id_outside_the_allow_list_is_refused() {
        let checks = Checks {
            audience: Audience::Exact {
                did: KNOT,
                services: &["tangled_knot", "tangled_appview"],
            },
            ..default_checks()
        };
        let aud = |aud: &str| {
            checks
                .check(&token("JWT", claims(aud, 940, 1_000)), 900)
                .map(drop)
        };
        assert!(aud("did:web:nel.pet#tangled_knot").is_ok());
        assert!(aud("did:web:nel.pet#tangled_appview").is_ok());
        assert!(
            aud("did:web:nel.pet").is_ok(),
            "no service id is the plain did"
        );
        assert!(matches!(
            aud("did:web:nel.pet#other"),
            Err(CheckError::ServiceMismatch { .. })
        ));
        assert!(matches!(
            aud("did:web:nel.pet#"),
            Err(CheckError::ServiceMismatch { .. })
        ));
    }

    #[test]
    fn a_strict_exp_with_no_iat_or_lifetime_checks_reproduces_tangled_axum() {
        let checks = Checks {
            skew_secs: 0,
            iat_not_future: false,
            max_lifetime_secs: None,
            ..default_checks()
        };
        let at = |iat: i64, exp: i64, now: i64| {
            checks
                .check(&token("JWT", claims(KNOT, iat, exp)), now)
                .map(drop)
        };
        assert!(at(0, 1_000, 999).is_ok());
        assert!(matches!(
            at(0, 1_000, 1_000),
            Err(CheckError::Expired { .. })
        ));
        assert!(
            at(5_000, 9_000, 999).is_ok(),
            "a future iat and a long life pass"
        );
        assert!(at(2_000, 1_500, 999).is_ok(), "exp before iat passes");
    }

    #[test]
    fn the_default_token_is_dead_once_its_skew_has_run_out() {
        let checks = default_checks();
        let at = |now: i64| {
            checks
                .check(&token("JWT", claims(KNOT, 940, 1_000)), now)
                .map(drop)
        };
        assert!(at(1_059).is_ok());
        assert!(matches!(at(1_060), Err(CheckError::Expired { .. })));
    }

    #[test]
    fn a_passed_token_is_to_be_remembered_until_its_skew_has_run_out() {
        let token = token("JWT", claims(KNOT, 940, 1_000));
        let passed = default_checks().check(&token, 900).unwrap();
        assert_eq!(passed.retain_until, 1_060);
        let strict = Checks {
            skew_secs: 0,
            ..default_checks()
        };
        let passed = strict.check(&token, 950).unwrap();
        assert_eq!(passed.retain_until, 1_000);
    }

    #[test]
    fn an_exp_at_the_edge_of_time_doesnt_overflow() {
        let checks = Checks {
            skew_secs: 60,
            ..default_checks()
        };
        let token = token("JWT", claims(KNOT, i64::MAX - 100, i64::MAX));
        assert_eq!(
            checks.check(&token, 900).unwrap_err(),
            CheckError::IssuedInFuture {
                iat: i64::MAX - 100,
                now: 900
            }
        );
        let checks = Checks {
            iat_not_future: false,
            max_lifetime_secs: None,
            ..checks
        };
        assert_eq!(checks.check(&token, 900).unwrap().retain_until, i64::MAX);
    }

    #[test]
    fn a_method_rule_decides_what_a_missing_or_other_binding_means() {
        let with = |rule: MethodRule<'_>, lxm: Option<&str>| {
            let mut body = json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940 });
            if let Some(lxm) = lxm {
                body["lxm"] = json!(lxm);
            }
            Checks {
                method: rule,
                ..default_checks()
            }
            .check(&token("JWT", body), 900)
            .map(drop)
        };
        assert!(with(MethodRule::AnyPresent, Some("x.y.z")).is_ok());
        assert!(with(MethodRule::AnyPresent, None).is_err());
        assert!(with(MethodRule::Ignored, None).is_ok());
        assert!(with(MethodRule::Ignored, Some("x.y.z")).is_ok());
        assert!(with(MethodRule::Is("x.y.z"), Some("x.y.z")).is_ok());
        assert!(with(MethodRule::Is("x.y.z"), Some("x.y.w")).is_err());
    }

    #[test]
    fn a_write_needs_a_jti_and_a_read_may_lack_one() {
        let with = |rule: JtiRule, jti: Option<&str>| {
            let mut body = claims(KNOT, 940, 1_000);
            if let Some(jti) = jti {
                body["jti"] = json!(jti);
            }
            let checks = Checks {
                jti: rule,
                ..default_checks()
            };
            checks
                .check(&token("JWT", body), 900)
                .map(|passed| passed.jti.map(str::to_owned))
        };
        assert_eq!(with(JtiRule::Required, Some("n1")), Ok(Some("n1".into())));
        assert_eq!(with(JtiRule::Required, None), Err(CheckError::MissingJti));
        assert_eq!(with(JtiRule::Ignored, None), Ok(None));
    }

    #[test]
    fn a_list_with_anything_but_strings_in_it_contains_nothing() {
        let run = |list: Value| {
            let mut body = claims(KNOT, 940, 1_000);
            body["repos"] = list;
            let bound = [("repos", Expect::Contains("did:plc:reef"))];
            Checks {
                bound: &bound,
                ..default_checks()
            }
            .check(&token("JWT", body), 900)
            .is_ok()
        };
        assert!(run(json!(["did:plc:reef", "did:plc:cove"])));
        for list in [
            json!(["did:plc:reef", 1]),
            json!([null, "did:plc:reef"]),
            json!(["did:plc:reef", ["did:plc:reef"]]),
        ] {
            assert!(!run(list.clone()), "{list}");
        }
    }

    #[test]
    fn bound_claims_are_held_to_what_is_expected_of_them() {
        let token = token("JWT", {
            let mut body = claims(KNOT, 940, 1_000);
            body["repos"] = json!(["did:plc:reef", "did:plc:cove"]);
            body["ref"] = json!("main");
            body["tag"] = json!(["main"]);
            body
        });
        let run = |bound: &[(&str, Expect<'_>)]| {
            Checks {
                bound,
                ..default_checks()
            }
            .check(&token, 900)
        };
        assert!(run(&[("repos", Expect::Contains("did:plc:cove"))]).is_ok());
        assert_eq!(
            run(&[("repos", Expect::Contains("did:plc:nope"))]).unwrap_err(),
            CheckError::Bound {
                name: "repos".into()
            }
        );
        assert!(
            run(&[("ref", Expect::Contains("main"))]).is_err(),
            "a string isn't a list"
        );
        assert!(
            run(&[("tag", Expect::Equals("main"))]).is_err(),
            "a list isn't a string"
        );
        assert!(run(&[("ref", Expect::Equals("main"))]).is_ok());
        assert!(run(&[("ref", Expect::Equals("dev"))]).is_err());
        assert!(
            run(&[("rev", Expect::Equals("main"))]).is_err(),
            "absent isn't equal"
        );
        assert!(run(&[("rev", Expect::EqualsIfPresent("main"))]).is_ok());
        assert!(run(&[("ref", Expect::EqualsIfPresent("main"))]).is_ok());
        assert!(run(&[("ref", Expect::EqualsIfPresent("dev"))]).is_err());
        assert!(run(&[("rev", Expect::Absent)]).is_ok());
        assert!(run(&[("ref", Expect::Absent)]).is_err());
    }
}
