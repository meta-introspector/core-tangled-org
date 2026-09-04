use gix_object::bstr::{BStr, BString, ByteSlice, ByteVec};

use crate::RefUpdateStatus;

/// Strip the pkt-line framing the report keeps *inside* the side-band.
///
/// With `side-band-64k` band 1 does not carry report text, it carries the whole `report-status`
/// pkt-line stream, chunked wherever the remote's band buffer ended (`pkt::frame_report` in knot,
/// `send-pack.c`'s second packetline reader in git). So demultiplexing the band leaves
/// `000eunpack ok\n`, not `unpack ok` — one more layer to peel before [`parse`] sees text.
///
/// Stops at the first flush, which is the report's own terminator.
pub(crate) fn unframe(mut input: &[u8]) -> Result<BString, gix_packetline::decode::Error> {
    use gix_packetline::decode::{Stream, streaming};

    let mut out = BString::default();
    while !input.is_empty() {
        let (line, consumed) = match streaming(input)? {
            Stream::Complete {
                line,
                bytes_consumed,
            } => (line, bytes_consumed),
            Stream::Incomplete { .. } => break,
        };
        input = &input[consumed..];
        let Some(data) = line.as_slice() else { break };
        out.push_str(data);
        if out.last() != Some(&b'\n') {
            out.push(b'\n');
        }
    }
    Ok(out)
}

/// The push produced no usable per-reference report.
///
/// [`Error::Unpack`] is a *legible* reply: the remote spoke the protocol and refused the packfile,
/// so nothing was applied. The other two mean the reply itself could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the remote could not unpack the packfile: {0}")]
    Unpack(BString),
    #[error("the remote sent no report at all")]
    Empty,
    #[error(
        "expected `unpack <result>`, `ok <ref>` or `ng <ref> <reason>` in the report, got {0:?}"
    )]
    MalformedLine(BString),
}

/// Parse the `report-status` reply
pub fn parse_report_v1(lines: &BStr) -> Result<Vec<RefUpdateStatus>, Error> {
    let mut lines = lines
        .lines()
        .map(|line| line.trim_end().as_bstr())
        .filter(|line| !line.is_empty());

    let first = lines.next().ok_or(Error::Empty)?;
    let unpack = first
        .strip_prefix(b"unpack ".as_slice())
        .ok_or_else(|| Error::MalformedLine(first.into()))?;
    if unpack != b"ok" {
        return Err(Error::Unpack(unpack.into()));
    }

    let mut out = Vec::new();
    for line in lines {
        let status = if let Some(name) = line.strip_prefix(b"ok ".as_slice()) {
            RefUpdateStatus {
                name: name.into(),
                status: Ok(()),
            }
        } else if let Some(rest) = line.strip_prefix(b"ng ".as_slice()) {
            // The grammar makes the reason mandatory, but a bare `ng <ref>` is still a legible
            // rejection: report it with an empty reason rather than failing the whole reply.
            let (name, reason) = match rest.find_byte(b' ') {
                Some(space) => (&rest[..space], &rest[space + 1..]),
                None => (rest, &[][..]),
            };
            RefUpdateStatus {
                name: name.into(),
                status: Err(reason.into()),
            }
        } else {
            return Err(Error::MalformedLine(line.into()));
        };
        out.push(status);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(name: &str) -> RefUpdateStatus {
        RefUpdateStatus {
            name: name.into(),
            status: Ok(()),
        }
    }

    fn ng(name: &str, why: &str) -> RefUpdateStatus {
        RefUpdateStatus {
            name: name.into(),
            status: Err(why.into()),
        }
    }

    #[test]
    fn a_mixed_reply_keeps_the_remotes_order() {
        let report = parse_report_v1(
            "unpack ok\n\
             ok refs/heads/main\n\
             ng refs/heads/next non-fast-forward\n\
             ok refs/heads/gone\n"
                .into(),
        )
        .unwrap();
        assert_eq!(
            report,
            [
                ok("refs/heads/main"),
                ng("refs/heads/next", "non-fast-forward"),
                ok("refs/heads/gone")
            ]
        );
    }

    #[test]
    fn every_ref_rejected_is_still_a_completed_exchange() {
        let report =
            parse_report_v1("unpack ok\nng refs/heads/main pre-receive hook declined\n".into())
                .expect("the pack unpacked");
        assert_eq!(report, [ng("refs/heads/main", "pre-receive hook declined")]);
    }

    #[test]
    fn a_failed_unpack_discards_the_per_ref_lines() {
        let err = parse_report_v1(
            "unpack index-pack abnormal exit\nng refs/heads/main unpacker error\n".into(),
        )
        .unwrap_err();
        assert_eq!(err, Error::Unpack("index-pack abnormal exit".into()));
    }

    #[test]
    fn a_reason_less_rejection_is_kept() {
        let report = parse_report_v1("unpack ok\nng refs/heads/main\n".into()).unwrap();
        assert_eq!(report, [ng("refs/heads/main", "")]);
    }

    /// What actually arrives on band 1: the report is a pkt-line stream of its own, and the band
    /// may cut it anywhere.
    #[test]
    fn a_side_band_report_is_unframed_before_it_is_parsed() {
        let framed = b"000eunpack ok\n0017ok refs/heads/main\n0000";
        let text = unframe(framed).expect("well-formed framing");
        assert_eq!(text, "unpack ok\nok refs/heads/main\n");
        assert_eq!(
            parse_report_v1(text.as_ref()).unwrap(),
            [ok("refs/heads/main")]
        );

        // Trailing junk after the report's own flush is not part of the report.
        assert_eq!(unframe(b"000eunpack ok\n0000ffff").unwrap(), "unpack ok\n");
        // A cut-off length prefix ends the report instead of failing the whole push.
        assert_eq!(unframe(b"000eunpack ok\n00").unwrap(), "unpack ok\n");
    }

    #[test]
    fn an_empty_reply_is_an_error() {
        assert!(matches!(parse_report_v1("".into()), Err(Error::Empty)));
    }

    #[test]
    fn an_unknown_line_is_an_error() {
        // we don't support `report-status-v2` yet.
        assert!(matches!(
            parse_report_v1("unpack ok\nok refs/heads/main\noption forced-update\n".into()),
            Err(Error::MalformedLine(_))
        ));
    }
}
