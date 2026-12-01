use std::sync::{Arc, OnceLock};

use bobbin_edge_index::{ClaimIndex, EdgeStore, upsert_record_indexes};
use bobbin_runtime::RuntimeHasher;
use bobbin_search::{RepoIndex, SearchError};
use bobbin_types::edges::Record;
use bobbin_types::record::RecordBody;
use bobbin_types::search::SearchableRecord;

pub(crate) struct PrivateCopy {
    records: Vec<Arc<RecordBody>>,
    edges: OnceLock<Arc<EdgeStore>>,
    search: OnceLock<Result<RepoIndex, SearchError>>,
}

impl PrivateCopy {
    pub(crate) fn new(records: Vec<Arc<RecordBody>>) -> Self {
        Self {
            records,
            edges: OnceLock::new(),
            search: OnceLock::new(),
        }
    }

    pub(crate) fn edges(&self) -> Arc<EdgeStore> {
        let store = self.edges.get_or_init(|| {
            let store = EdgeStore::new(RuntimeHasher::default());
            // `ClaimIndex` only decides manifest edges, which nothing reads from a copy
            let claims = ClaimIndex::new();
            for (body, record) in self.parsed() {
                if let Ok(edges) = record.extract_edges(&body.uri) {
                    upsert_record_indexes(&store, &claims, &body.uri, edges, &record);
                }
            }
            Arc::new(store)
        });
        Arc::clone(store)
    }

    pub(crate) fn search(&self) -> Result<&RepoIndex, &SearchError> {
        self.search
            .get_or_init(|| {
                RepoIndex::build(self.parsed().filter_map(|(body, record)| {
                    let searchable = SearchableRecord::try_from_record(record)?;
                    Some(searchable.to_search_doc(&body.uri))
                }))
            })
            .as_ref()
    }

    fn parsed(&self) -> impl Iterator<Item = (&RecordBody, Record)> {
        self.records.iter().filter_map(|body| {
            let collection = body.uri.collection()?;
            let record = Record::from_json_bytes(&collection, &body.value).ok()?;
            Some((body.as_ref(), record))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use bobbin_search::SearchRequest;
    use bobbin_testkit::{at, did};
    use bobbin_types::edges::TICKET_ISSUE_KIND;
    use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
    use bytes::Bytes;
    use jacquard_common::types::string::Cid;
    use serde_json::{Value, json};

    use super::*;

    const REPO: &str = "did:plc:reef";
    const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

    fn body(collection: &str, rkey: &str, value: Value) -> Arc<RecordBody> {
        Arc::new(RecordBody {
            uri: at(&format!("at://{REPO}/{collection}/{rkey}")),
            cid: Cid::new_owned(CID.as_bytes()).unwrap(),
            value: Bytes::from(value.to_string()),
        })
    }

    fn full_space() -> Vec<Arc<RecordBody>> {
        let created = "2026-11-10T00:00:00Z";
        (0..10_000)
            .map(|n| {
                let ticket = json!({
                    "uri": format!("at://{REPO}/org.tangled.track.ticket/t{}", n / 5),
                    "cid": CID,
                });
                match n % 5 {
                    0 | 1 => body(
                        "org.tangled.track.ticket",
                        &format!("t{}", n / 5 * 2 + n % 5),
                        json!({
                            "$type": "org.tangled.track.ticket",
                            "title": {
                                "$type": "org.tangled.markup.markdown#inline",
                                "text": format!("kelp forest {n}"),
                            },
                            "state": "open",
                            "createdAt": created,
                        }),
                    ),
                    2 | 3 => body(
                        "org.tangled.feed.comment",
                        &format!("c{n}"),
                        json!({
                            "$type": "org.tangled.feed.comment",
                            "subject": ticket,
                            "body": {
                                "$type": "org.tangled.markup.markdown",
                                "text": "tide pools",
                            },
                            "createdAt": created,
                        }),
                    ),
                    _ => body(
                        "org.tangled.feed.reaction",
                        &format!("r{n}"),
                        json!({
                            "$type": "org.tangled.feed.reaction",
                            "subject": ticket,
                            "reaction": "\u{1f440}",
                            "createdAt": created,
                        }),
                    ),
                }
            })
            .collect()
    }

    #[test]
    #[ignore = "a timing, run it on purpose"]
    #[allow(clippy::print_stdout)]
    fn building_a_full_spaces_copy() {
        let copy = PrivateCopy::new(full_space());
        let started = Instant::now();
        let edges = copy.edges();
        let edges_took = started.elapsed();
        let started = Instant::now();
        let index = copy.search().unwrap();
        let search_took = started.elapsed();
        println!("10k records: edges built in {edges_took:?}, search index in {search_took:?}");
        let issues = EdgeKey::new(nsid_static(TICKET_ISSUE_KIND), SubjectRef::Did(did(REPO)));
        assert_eq!(edges.count(&issues), 4_000);
        let mut request = SearchRequest::words("kelp", 10);
        request.filters.repo = Some(did(REPO));
        assert_eq!(index.search(&request).unwrap().total, 4_000);
    }
}
