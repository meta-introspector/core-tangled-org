use std::fmt;
use std::io::{self, BufRead, Write};
use std::time::UNIX_EPOCH;

use secrecy::ExposeSecret as _;

pub const USERNAME: &str = "x-tangled-token";

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("git sent the line {0:?}, which has no `=`")]
    NoEquals(String),
    #[error("reading the request from git")]
    Read(#[from] io::Error),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub protocol: String,
    pub host: String,
    pub username: Option<String>,
}

impl Request {
    pub fn parse(input: impl BufRead) -> Result<Self, ParseError> {
        let mut request = Self::default();
        for line in input.lines() {
            let line = line?;
            if line.is_empty() {
                break;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| ParseError::NoEquals(line.clone()))?;
            match key {
                "protocol" => request.protocol = value.to_owned(),
                "host" => request.host = value.to_owned(),
                "username" => request.username = Some(value.to_owned()),
                _ => {}
            }
        }
        Ok(request)
    }

    pub fn knot(&self) -> Option<Knot> {
        let secure = match self.protocol.as_str() {
            "https" => true,
            "http" => is_loopback(&self.host),
            _ => false,
        };
        let username = self
            .username
            .as_deref()
            .is_none_or(|name| name.is_empty() || name == USERNAME);
        (secure && username && !self.host.is_empty()).then(|| Knot(self.host.clone()))
    }
}

fn is_loopback(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    };
    matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Knot(String);

impl Knot {
    pub fn new(host: impl Into<String>) -> Self {
        Self(host.into())
    }

    pub fn host(&self) -> &str {
        &self.0
    }

    pub fn url(&self) -> String {
        format!("https://{}", self.0)
    }
}

impl fmt::Display for Knot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub enum Reply {
    Silent,
    Credential(tangled::current::ServiceAuthToken),
    Quit,
}

impl Reply {
    pub fn write(&self, mut out: impl Write) -> io::Result<()> {
        match self {
            Self::Silent => Ok(()),
            Self::Credential(token) => {
                writeln!(out, "username={USERNAME}")?;
                writeln!(out, "password={}", token.token.expose_secret())?;
                if let Some(seconds) = token
                    .expires
                    .and_then(|expires| expires.duration_since(UNIX_EPOCH).ok())
                    .map(|since| since.as_secs())
                {
                    writeln!(out, "password_expiry_utc={seconds}")?;
                }
                Ok(())
            }
            Self::Quit => writeln!(out, "quit=1"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn parse(input: &str) -> Request {
        Request::parse(input.as_bytes()).unwrap()
    }

    fn reply(reply: &Reply) -> String {
        let mut out = Vec::new();
        reply.write(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn reads_up_to_the_blank_line() {
        let request = parse(
            "capability[]=authtype\ncapability[]=state\nprotocol=https\nhost=knot1.tangled.sh\n\nhost=other\n",
        );
        assert_eq!(request.protocol, "https");
        assert_eq!(request.host, "knot1.tangled.sh");
        assert_eq!(request.username, None);
    }

    #[test]
    fn reads_to_the_end_without_a_blank_line() {
        assert_eq!(parse("protocol=https\nhost=knot.test").host, "knot.test");
    }

    #[test]
    fn values_may_hold_equals_signs() {
        assert_eq!(
            parse("protocol=https\nhost=knot.test\nusername=a=b\n").username,
            Some("a=b".into())
        );
    }

    #[test]
    fn refuses_a_line_without_equals() {
        assert!(matches!(
            Request::parse("protocol https\n".as_bytes()),
            Err(ParseError::NoEquals(line)) if line == "protocol https"
        ));
    }

    #[test]
    fn answers_https_with_no_username_or_ours() {
        for input in [
            "protocol=https\nhost=knot.test\n",
            "protocol=https\nhost=knot.test\nusername=\n",
            "protocol=https\nhost=knot.test\nusername=x-tangled-token\n",
        ] {
            assert_eq!(parse(input).knot(), Some(Knot::new("knot.test")), "{input}");
        }
    }

    #[test]
    fn leaves_other_requests_to_other_helpers() {
        for input in [
            "protocol=http\nhost=knot.test\n",
            "protocol=ssh\nhost=knot.test\n",
            "protocol=https\nhost=knot.test\nusername=alice\n",
            "protocol=https\n",
            "host=knot.test\n",
        ] {
            assert_eq!(parse(input).knot(), None, "{input}");
        }
    }

    #[test]
    fn answers_plain_http_on_loopback_only() {
        for host in ["localhost", "localhost:5555", "127.0.0.1:80", "[::1]:8080"] {
            let input = format!("protocol=http\nhost={host}\n");
            assert_eq!(parse(&input).knot(), Some(Knot::new(host)), "{host}");
        }
        for host in ["localhost.example.com", "knot.test:5555"] {
            let input = format!("protocol=http\nhost={host}\n");
            assert_eq!(parse(&input).knot(), None, "{host}");
        }
    }

    fn token(expires: Option<std::time::SystemTime>) -> Reply {
        Reply::Credential(tangled::current::ServiceAuthToken {
            token: "jwt".into(),
            audience: tangled::Did::new_static("did:web:knot.test").unwrap(),
            method: tangled::Nsid::new_static("org.tangled.git.receivePack").unwrap(),
            expires,
        })
    }

    #[test]
    fn writes_the_token_as_the_password() {
        let expires = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(
            reply(&token(Some(expires))),
            "username=x-tangled-token\npassword=jwt\npassword_expiry_utc=1800000000\n"
        );
        assert_eq!(
            reply(&token(None)),
            "username=x-tangled-token\npassword=jwt\n"
        );
    }

    #[test]
    fn silence_and_quit() {
        assert_eq!(reply(&Reply::Silent), "");
        assert_eq!(reply(&Reply::Quit), "quit=1\n");
    }
}
