use std::sync::{Arc, OnceLock};

use bobbin_edge_index::{ClaimIndex, EdgeStore, upsert_record_indexes};
use bobbin_runtime::RuntimeHasher;
use bobbin_types::edges::Record;
use bobbin_types::record::RecordBody;

pub(crate) struct PrivateCopy {
    records: Vec<Arc<RecordBody>>,
    edges: OnceLock<Arc<EdgeStore>>,
}

impl PrivateCopy {
    pub(crate) fn new(records: Vec<Arc<RecordBody>>) -> Self {
        Self {
            records,
            edges: OnceLock::new(),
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

    fn parsed(&self) -> impl Iterator<Item = (&RecordBody, Record)> {
        self.records.iter().filter_map(|body| {
            let collection = body.uri.collection()?;
            let record = Record::from_json_bytes(&collection, &body.value).ok()?;
            Some((body.as_ref(), record))
        })
    }
}
