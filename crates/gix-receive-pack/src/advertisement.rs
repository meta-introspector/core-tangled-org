use std::collections::HashMap;

use gix_hash::ObjectId;
use gix_object::bstr::{BStr, BString, ByteSlice};
use gix_ref::FullName;
use gix_transport::client::Capabilities;

use crate::ReceivePackAdvertisement;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("expected `<hex-oid> <name>` in the ref advertisement, got {0:?}")]
    MalformedRefLine(BString),
    #[error("the remote advertised {name:?}, which is not a valid reference name")]
    InvalidRefName {
        name: BString,
        source: gix_ref::name::Error,
    },
    #[error("the remote advertised the unknown hash algorithm {0:?}")]
    UnsupportedObjectFormat(BString),
    #[error(transparent)]
    ObjectId(#[from] gix_hash::decode::Error),
}

impl ReceivePackAdvertisement {
    pub fn object_hash(&self) -> Result<gix_hash::Kind, Error> {
        self.capabilities.object_hash()
    }
}

pub trait CapabilitiesExt {
    fn object_hash(&self) -> Result<gix_hash::Kind, Error>;
}

impl CapabilitiesExt for Capabilities {
    fn object_hash(&self) -> Result<gix_hash::Kind, Error> {
        match self.capability("object-format").and_then(|c| c.value()) {
            Some(format) => format
                .to_str()
                .ok()
                .and_then(|f| f.parse().ok())
                .ok_or_else(|| Error::UnsupportedObjectFormat(format.into())),
            None => Ok(gix_hash::Kind::Sha1),
        }
    }
}

pub fn from_v1_lines(lines: &BStr) -> Result<(HashMap<FullName, ObjectId>, Vec<ObjectId>), Error> {
    let mut remote_refs = HashMap::new();
    let mut advertised_haves = Vec::new();

    for line in lines.lines() {
        let line = line.trim_end().as_bstr();
        if line.is_empty() {
            continue;
        }
        let Some(space) = line.find_byte(b' ') else {
            return Err(Error::MalformedRefLine(line.into()));
        };
        let (hex, name) = line.split_at(space);
        let name = name[1..].as_bstr();
        if name.is_empty() {
            return Err(Error::MalformedRefLine(line.into()));
        }
        // `shallow <oid>` is not used on `git-receive-pack`.
        if hex == b"shallow" {
            continue;
        }
        // happens on two cases we don't care:
        // 1. peeled refs: `<oid> refs/tags/v1^{}`
        // 2. empty repository: `<zero-id> capabilities^{}`
        if name.ends_with(b"^{}") {
            continue;
        }
        let id = ObjectId::from_hex(hex)?;
        if name == ".have" {
            advertised_haves.push(id);
            continue;
        }
        let name = FullName::try_from(name).map_err(|source| Error::InvalidRefName {
            name: name.into(),
            source,
        })?;
        remote_refs.insert(name, id);
    }

    Ok((remote_refs, advertised_haves))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const NULL: &str = "0000000000000000000000000000000000000000";

    fn parse(lines: &str) -> (HashMap<FullName, ObjectId>, Vec<ObjectId>) {
        from_v1_lines(lines.into()).expect("valid advertisement")
    }

    #[test]
    fn haves_are_split_out_before_refname_validation() {
        let (refs, haves) = parse(&format!(
            "{A} refs/heads/main\n\
             {B} .have\n\
             {A} .have\n"
        ));
        assert_eq!(refs.len(), 1, "`.have` is not a ref");
        assert_eq!(
            refs[&FullName::try_from("refs/heads/main").unwrap()],
            ObjectId::from_hex(A.as_bytes()).unwrap()
        );
        assert_eq!(
            haves,
            [
                ObjectId::from_hex(B.as_bytes()).unwrap(),
                ObjectId::from_hex(A.as_bytes()).unwrap()
            ],
            "duplicates of an advertised ref are kept: they are a set of objects, not a map"
        );
    }

    #[test]
    fn peeled_tags_and_the_empty_repo_carrier_are_skipped() {
        let (refs, haves) = parse(&format!(
            "{NULL} capabilities^{{}}\n\
             {A} refs/tags/v1\n\
             {B} refs/tags/v1^{{}}\n"
        ));
        assert_eq!(refs.len(), 1);
        assert_eq!(
            refs[&FullName::try_from("refs/tags/v1").unwrap()],
            ObjectId::from_hex(A.as_bytes()).unwrap(),
            "the unpeeled value is the one `expected_old` must match"
        );
        assert!(haves.is_empty());
    }

    #[test]
    fn shallow_boundaries_are_tolerated() {
        let (refs, _) = parse(&format!("shallow {A}\n{B} refs/heads/main\n"));
        assert_eq!(refs.len(), 1);
    }

    #[test]
    fn empty_advertisement_is_not_an_error() {
        let (refs, haves) = parse("");
        assert!(refs.is_empty() && haves.is_empty());
    }

    #[test]
    fn a_line_without_a_space_is_rejected() {
        assert!(matches!(
            from_v1_lines(A.into()),
            Err(Error::MalformedRefLine(_))
        ));
    }

    #[test]
    fn an_invalid_refname_is_rejected_by_name() {
        let err = from_v1_lines(format!("{A} refs/heads/..\n").as_str().into()).unwrap_err();
        assert!(matches!(err, Error::InvalidRefName { .. }), "got {err:?}");
    }

    #[test]
    fn object_format_defaults_to_sha1() {
        let advertised = |caps: &str| {
            let (capabilities, _) =
                gix_transport::client::Capabilities::from_bytes(format!("\0{caps}").as_bytes())
                    .unwrap();
            ReceivePackAdvertisement {
                server_protocol_version: gix_transport::Protocol::V1,
                capabilities,
                remote_refs: HashMap::new(),
                advertised_haves: Vec::new(),
            }
        };
        assert_eq!(
            advertised("report-status").object_hash().unwrap(),
            gix_hash::Kind::Sha1
        );
        assert_eq!(
            advertised("report-status object-format=sha256")
                .object_hash()
                .unwrap(),
            gix_hash::Kind::Sha256
        );
        assert!(matches!(
            advertised("report-status object-format=sha3").object_hash(),
            Err(Error::UnsupportedObjectFormat(_))
        ));
    }
}
