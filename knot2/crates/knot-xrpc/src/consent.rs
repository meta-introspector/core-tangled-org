use knot_atproto::RecordPresence;
use knot_cobs::Standing;
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, AtUri, DidRkey, KnotId, Nsid};
use serde::Deserialize;

use crate::XrpcState;
use crate::error::XrpcError;

#[derive(Clone, Copy)]
pub(crate) enum Acceptances {
    OfMembership,
    OfCollaboration,
}

impl Acceptances {
    fn as_str(self) -> &'static str {
        match self {
            Self::OfMembership => knot_consent::OF_MEMBERSHIP,
            Self::OfCollaboration => knot_consent::OF_COLLABORATION,
        }
    }

    fn nsid(self) -> Nsid {
        Nsid::new_static(self.as_str()).expect("acceptance collection names must parse as nsids")
    }
}

#[derive(Deserialize)]
pub(crate) struct AcceptanceInput {
    pub(crate) acceptance: AtUri,
}

pub(crate) struct AcceptanceRef {
    author: AccountDid,
    subject: DidRkey,
    collection: Acceptances,
}

impl AcceptanceRef {
    pub(crate) fn parse(uri: &AtUri, collection: Acceptances) -> Result<Self, XrpcError> {
        let author = AccountDid::new(uri.authority().as_str())
            .map_err(|_| XrpcError::invalid_request("acceptance authority must be a DID"))?;
        let named = uri
            .collection()
            .ok_or_else(|| XrpcError::invalid_request("no collection in the acceptance at-uri"))?;
        if named.as_str() != collection.as_str() {
            let (wanted, named) = (collection.as_str(), named.as_str());
            return Err(XrpcError::invalid_request(format!(
                "acceptance belongs in {wanted}, and this one is in {named}"
            )));
        }
        let rkey = uri
            .rkey()
            .ok_or_else(|| XrpcError::invalid_request("no record key in the acceptance at-uri"))?;
        let subject = DidRkey::new(rkey.as_str()).map_err(|_| {
            XrpcError::invalid_request("acceptance record key must be a bare DID")
        })?;
        Ok(Self {
            author,
            subject,
            collection,
        })
    }

    pub(crate) fn subject(&self) -> &DidRkey {
        &self.subject
    }

    pub(crate) fn written_by(self, actor: &AccountDid) -> Result<Acceptance, XrpcError> {
        match self.author == *actor {
            true => Ok(Acceptance(self)),
            false => Err(XrpcError::forbidden(
                "acceptance at-uri must point at your own repository",
            )),
        }
    }
}

pub(crate) struct Acceptance(AcceptanceRef);

impl Acceptance {
    pub(crate) fn names_knot(&self, knot: &KnotId) -> Result<(), XrpcError> {
        match self.0.subject.as_str() == knot.as_str() {
            true => Ok(()),
            false => Err(XrpcError::forbidden("this acceptance is for another knot")),
        }
    }

    pub(crate) async fn require_published<H: HttpTransport, C: Clock>(
        &self,
        state: &XrpcState<H, C>,
    ) -> Result<(), XrpcError> {
        match state
            .atproto
            .subject_record_present(&self.0.author, &self.0.collection.nsid(), &self.0.subject)
            .await
        {
            Ok(RecordPresence::Present) => Ok(()),
            Ok(RecordPresence::Absent) => Err(XrpcError::forbidden(
                "no acceptance record in your repository, so write it first",
            )),
            Err(error) => Err(XrpcError::upstream_unavailable(format!(
                "acceptance lookup failed: {error}"
            ))),
        }
    }
}

pub(crate) enum Consent {
    Awaited,
    Recorded,
}

pub(crate) fn consent_gate(
    standing: Resolved<Option<Standing>>,
    no_offer: &'static str,
) -> Result<Consent, XrpcError> {
    match standing {
        Resolved::Ready(Some(Standing::Accepted { .. })) => Ok(Consent::Recorded),
        Resolved::Ready(Some(Standing::Invited | Standing::Grandfathered { .. })) => {
            Ok(Consent::Awaited)
        }
        Resolved::Ready(None) => Err(XrpcError::forbidden(no_offer)),
        Resolved::Warming => Err(XrpcError::warming(
            "roster projection is still warming, retry shortly",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(authority: &str, collection: &str, rkey: &str) -> String {
        format!("at://{authority}/{collection}/{rkey}")
    }

    #[test]
    fn an_acceptance_at_uri_parses_with_its_own_collection_and_a_did_at_both_ends() {
        let nel = "did:web:nel.pet";
        let knot = "did:web:knot.nel.pet";
        let mine = Acceptances::OfMembership.as_str();
        let theirs = Acceptances::OfCollaboration.as_str();
        [
            (uri(nel, mine, knot), true),
            (uri(nel, theirs, knot), false),
            (uri("nel.pet", mine, knot), false),
            (uri(nel, mine, "did:web:localhost:3000"), false),
            (format!("at://{nel}/{mine}"), false),
        ]
        .into_iter()
        .for_each(|(raw, parses)| {
            let input: AcceptanceInput = serde_json::from_value(serde_json::json!({
                "acceptance": &raw,
            }))
            .expect("every row is a syntactic at-uri; parse judges the rest");
            assert_eq!(
                AcceptanceRef::parse(&input.acceptance, Acceptances::OfMembership).is_ok(),
                parses,
                "{raw}"
            );
        });
    }
}
