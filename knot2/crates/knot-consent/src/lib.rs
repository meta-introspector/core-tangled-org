use std::pin::Pin;

use knot_atproto::{Atproto, RecordPresence};
use knot_index::{Acceptance, Acceptances, Read, Reading};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, DidRkey, KnotId, Nsid};

pub const OF_MEMBERSHIP: &str = "sh.tangled.knot.memberAcceptance";
pub const OF_COLLABORATION: &str = "sh.tangled.repo.collaboratorAcceptance";

pub struct Pds<'a, H, C> {
    atproto: &'a Atproto<H, C>,
    knot: &'a KnotId,
}

impl<'a, H, C> Pds<'a, H, C> {
    pub const fn reading(atproto: &'a Atproto<H, C>, knot: &'a KnotId) -> Self {
        Self { atproto, knot }
    }
}

impl<H: HttpTransport, C: Clock> Acceptances for Pds<'_, H, C> {
    fn read<'a>(
        &'a self,
        scope: Acceptance<'a>,
        subject: &'a AccountDid,
    ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>> {
        Box::pin(async move {
            let (collection, named) = match scope {
                Acceptance::OfMembership => (OF_MEMBERSHIP, self.knot.as_str()),
                Acceptance::OfCollaboration(repo) => (OF_COLLABORATION, repo.as_str()),
            };
            let collection =
                Nsid::new_static(collection).expect("acceptance collections are literal nsids");
            let taken = |reading| Read::taken(reading, self.atproto.now().seconds());
            let Ok(rkey) = DidRkey::new(named) else {
                tracing::warn!(
                    named,
                    "acceptance record key isn't a DID this knot can ask a PDS for, so no \
                     acceptance for it can exist anywhere"
                );
                return taken(Reading::Absent);
            };
            match self
                .atproto
                .subject_record_present(subject, &collection, &rkey)
                .await
            {
                Ok(RecordPresence::Present) => taken(Reading::Present),
                Ok(RecordPresence::Absent) => taken(Reading::Absent),
                Err(error) => {
                    let gone = error.is_gone();
                    tracing::debug!(subject = subject.as_str(), %error, gone, "acceptance record didn't resolve");
                    match gone {
                        true => taken(Reading::Absent),
                        false => taken(Reading::Unreachable),
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use bytes::Bytes;
    use http::StatusCode;
    use knot_atproto::PlcDirectory;
    use knot_runtime::{FakeHttp, HttpResponse, ManualClock};
    use knot_types::{RepoDid, UnixMicros};

    const NOW: u64 = 1_000_000_000;

    fn knot() -> KnotId {
        KnotId::new("did:web:nel.pet").unwrap()
    }

    async fn reading_for(status: StatusCode, scope: Acceptance<'_>) -> Read {
        let atproto = Atproto::new(
            FakeHttp::new(move |_| {
                Ok(HttpResponse {
                    status,
                    headers: http::HeaderMap::new(),
                    body: Bytes::new(),
                })
            }),
            ManualClock::new(UnixMicros::new(NOW)),
            knot(),
            PlcDirectory::new(url::Url::parse("https://plc.directory/").unwrap()).unwrap(),
        );
        let knot = knot();
        Pds::reading(&atproto, &knot)
            .read(scope, &AccountDid::new("did:plc:squid").unwrap())
            .await
    }

    fn taken(reading: Reading) -> Read {
        Read::taken(reading, UnixMicros::new(NOW).seconds())
    }

    #[tokio::test]
    async fn a_404_settles_the_read_and_a_500_opens_the_grace_window() {
        assert_eq!(
            reading_for(StatusCode::NOT_FOUND, Acceptance::OfMembership).await,
            taken(Reading::Absent),
            "a directory that answers 404 answered, so the grace window has nothing to cover \
             and a deleted account loses the standing at the next use"
        );
        assert_eq!(
            reading_for(StatusCode::INTERNAL_SERVER_ERROR, Acceptance::OfMembership).await,
            taken(Reading::Unreachable),
            "a 500 is an outage rather than an answer, and telling the two apart is the whole \
             difference between a bounded grace and a revocation"
        );
    }

    #[tokio::test]
    async fn ported_repository_settles_absent_from_its_did_alone() {
        let ported = RepoDid::new("did:web:nel.pet%3A8080").unwrap();
        assert_eq!(
            reading_for(StatusCode::OK, Acceptance::OfCollaboration(&ported)).await,
            taken(Reading::Absent),
            "a record key comes from the bare host, so a ported did settles Absent unasked"
        );
    }
}
