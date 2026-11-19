use std::any::Any;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use bobbin_edge_index::{ParsedCid, RecordOutcome, Settlement, Settlements, Watch};
use bobbin_types::{ids::nsid_static, record::RecordBody};
use chrono::{DateTime, Utc};
use jacquard_common::DefaultStr;
use jacquard_common::IntoStatic;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use jacquard_common::types::tid::Tid;
use parking_lot::RwLock;
use url::Url;

use crate::served::admit;

const MAX_RECORDS_PER_SPACE: usize = 10_000;
const MAX_RECORDS_TOTAL: usize = 100_000;
pub(crate) const MEMBERSHIP: [&str; 2] = [
    "org.tangled.repo.manifest",
    "org.tangled.graph.collaborator",
];

#[derive(Clone, Debug)]
pub enum PrivateHit {
    Serve(Arc<RecordBody>),
    Deny,
    Missing,
}

type Derived = Arc<OnceLock<Arc<dyn Any + Send + Sync>>>;

#[derive(Debug)]
struct PrivateSpace {
    origin: Url,
    expires_at: Option<DateTime<Utc>>,
    watermark: Option<Tid>,
    count: usize,
    records: BTreeMap<Nsid<DefaultStr>, HashMap<Rkey<DefaultStr>, Arc<RecordBody>>>,
    collaborators: BTreeSet<Did<DefaultStr>>,
    owner: Option<Did<DefaultStr>>,
    slug: Option<String>,
    claimed: Option<(Did<DefaultStr>, String)>,
    derived: Derived,
}

impl PrivateSpace {
    fn new(origin: Url, expires_at: Option<DateTime<Utc>>) -> Self {
        Self {
            origin,
            expires_at,
            watermark: None,
            count: 0,
            records: BTreeMap::new(),
            collaborators: BTreeSet::new(),
            owner: None,
            slug: None,
            claimed: None,
            derived: Derived::default(),
        }
    }

    // letting a viewer in marks the request, and a marked request is answered no-store
    fn member(&self, viewer: Option<&Did<DefaultStr>>) -> Option<Member<'_>> {
        let permitted = match viewer.zip(self.owner.as_ref()) {
            Some((viewer, owner)) if viewer == owner => true,
            Some((viewer, _)) => self.collaborators.contains(viewer),
            None => false,
        };
        (permitted && self.claimed() && admit()).then_some(Member(self))
    }

    // the manifest is the knot's word, and anyone can make a knot name them as owner
    fn claimed(&self) -> bool {
        match (&self.claimed, &self.owner, &self.slug) {
            (Some((owner, slug)), Some(manifest_owner), Some(manifest_slug)) => {
                owner == manifest_owner && slug == manifest_slug
            }
            _ => false,
        }
    }

    // what a declaration is wanted for, once the manifest names one
    fn unclaimed(&self) -> Option<(Did<DefaultStr>, String)> {
        if self.claimed() {
            return None;
        }
        self.owner.clone().zip(self.slug.clone())
    }

    fn derive(&mut self, collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>, value: &[u8]) {
        if collection == &nsid_static("org.tangled.repo.manifest") {
            if let Ok(fields) = serde_json::from_slice::<serde_json::Value>(value) {
                self.owner = fields["declaration"]["owner"]
                    .as_str()
                    .and_then(|owner| Did::new_owned(owner).ok());
                self.slug = fields["declaration"]["name"]
                    .as_str()
                    .map(str::to_ascii_lowercase);
            }
        } else if collection == &nsid_static("org.tangled.graph.collaborator")
            && let Some(collaborator) = Did::new_owned(rkey.as_ref()).ok()
        {
            self.collaborators.insert(collaborator);
        }
    }

    fn underive(&mut self, collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>) {
        if collection == &nsid_static("org.tangled.repo.manifest") {
            self.owner = None;
            self.slug = None;
        } else if collection == &nsid_static("org.tangled.graph.collaborator")
            && let Some(collaborator) = Did::new_owned(rkey.as_ref()).ok()
        {
            self.collaborators.remove(&collaborator);
        }
    }
}

struct Member<'a>(&'a PrivateSpace);

impl<'a> Member<'a> {
    fn record(
        &self,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<&'a Arc<RecordBody>> {
        self.0.records.get(collection)?.get(rkey)
    }

    fn collection(
        &self,
        collection: &Nsid<DefaultStr>,
    ) -> Option<&'a HashMap<Rkey<DefaultStr>, Arc<RecordBody>>> {
        self.0.records.get(collection)
    }

    fn records(&self) -> impl Iterator<Item = &'a Arc<RecordBody>> + use<'a> {
        self.0.records.values().flat_map(HashMap::values)
    }

    fn derived(&self) -> &'a Derived {
        &self.0.derived
    }

    fn syncing(&self) -> bool {
        self.0.watermark.is_none()
    }
}

#[derive(Default)]
pub struct PrivateIndex {
    spaces: RwLock<HashMap<Did<DefaultStr>, PrivateSpace>>,
    /// kept off the shared `Settlements` because non-members watch it
    settlements: Arc<Settlements>,
}

impl PrivateIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reader(self: &Arc<Self>) -> PrivateReader {
        PrivateReader(Arc::clone(self))
    }

    pub fn contains(&self, repo: &Did<DefaultStr>) -> bool {
        self.spaces.read().contains_key(repo)
    }

    pub fn permits(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        self.spaces
            .read()
            .get(repo)
            .is_some_and(|space| space.member(viewer).is_some())
    }

    pub fn syncing(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        self.spaces
            .read()
            .get(repo)
            .and_then(|space| space.member(viewer))
            .is_some_and(|member| member.syncing())
    }

    pub fn resolve(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<PrivateHit> {
        let spaces = self.spaces.read();
        let Some(member) = spaces.get(repo)?.member(viewer) else {
            return Some(PrivateHit::Deny);
        };
        Some(
            member
                .record(collection, rkey)
                .map(|body| PrivateHit::Serve(Arc::clone(body)))
                .unwrap_or(PrivateHit::Missing),
        )
    }

    pub fn repo_by_name(
        &self,
        owner: &Did<DefaultStr>,
        slug: &str,
        viewer: Option<&Did<DefaultStr>>,
    ) -> Option<Did<DefaultStr>> {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| {
                space.owner.as_ref() == Some(owner) && space.slug.as_deref() == Some(slug)
            })
            .find(|(_, space)| space.member(viewer).is_some())
            .map(|(repo, _)| repo)
            .cloned()
    }

    pub fn records(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
    ) -> Option<Vec<Arc<RecordBody>>> {
        let spaces = self.spaces.read();
        let member = spaces.get(repo)?.member(viewer)?;
        Some(
            member
                .collection(collection)
                .map(|tier| {
                    let mut rows: Vec<(&Rkey<DefaultStr>, &Arc<RecordBody>)> =
                        tier.iter().collect();
                    rows.sort_by(|(left, _), (right, _)| right.as_ref().cmp(left.as_ref()));
                    rows.into_iter().map(|(_, body)| Arc::clone(body)).collect()
                })
                .unwrap_or_default(),
        )
    }

    pub fn derived<T: Any + Send + Sync>(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        build: impl FnOnce(Vec<Arc<RecordBody>>) -> T,
    ) -> Option<Arc<T>> {
        let (slot, records) = {
            let spaces = self.spaces.read();
            let member = spaces.get(repo)?.member(viewer)?;
            let records = match member.derived().get() {
                Some(_) => Vec::new(),
                None => member.records().cloned().collect(),
            };
            (Arc::clone(member.derived()), records)
        };
        let made = slot.get_or_init(|| Arc::new(build(records)));
        Some(
            Arc::clone(made)
                .downcast()
                .expect("a space's records only ever derive one type"),
        )
    }

    pub fn watch(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        uri: &AtUri<DefaultStr>,
        cid: Option<ParsedCid>,
    ) -> Option<Watch> {
        let collection = uri.collection().map(Nsid::into_static)?;
        let rkey = uri.rkey().map(|r| r.convert::<DefaultStr>())?;
        let held = {
            let spaces = self.spaces.read();
            spaces
                .get(repo)?
                .member(viewer)?
                .record(&collection, &rkey)
                .and_then(|body| body.cid.to_ipld().ok())
                .map(ParsedCid::from)
                .filter(|held| cid.is_none_or(|want| *held == want))
        };
        Some(match held {
            Some(held) => Watch::Settled(Settlement {
                source: uri.clone(),
                cid: Some(held),
                outcome: RecordOutcome::Indexed,
            }),
            // writes in the unlocked gap still hit because `Settlements` buffers recent ones
            None => self.settlements.watch(uri, cid),
        })
    }

    pub fn watermark(&self, repo: &Did<DefaultStr>) -> Option<Tid> {
        self.spaces
            .read()
            .get(repo)
            .and_then(|s| s.watermark.clone())
    }

    /// the repos whose manifest names an owner and a slug that no declaration is known for
    pub fn unclaimed(&self) -> Vec<Did<DefaultStr>> {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| space.unclaimed().is_some())
            .map(|(repo, _)| repo.clone())
            .collect()
    }

    pub fn unclaimed_manifest(&self, repo: &Did<DefaultStr>) -> Option<(Did<DefaultStr>, String)> {
        self.spaces.read().get(repo)?.unclaimed()
    }

    /// `owner` and `slug` are what the owner's declaration was seen for, and only a manifest that
    /// still says the same lets anyone in
    pub fn claim(&self, repo: &Did<DefaultStr>, owner: Did<DefaultStr>, slug: String) {
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.claimed = Some((owner, slug));
        }
    }

    pub fn set_watermark(&self, repo: &Did<DefaultStr>, rev: Tid) {
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.watermark = Some(rev);
        }
    }

    pub fn note_space(
        &self,
        origin: Url,
        repo: &Did<DefaultStr>,
        expires_at: Option<DateTime<Utc>>,
    ) {
        let mut spaces = self.spaces.write();
        let space = spaces
            .entry(repo.clone())
            .or_insert_with(|| PrivateSpace::new(origin.clone(), expires_at));
        space.origin = origin;
        space.expires_at = expires_at;
    }

    pub fn put_record(&self, repo: &Did<DefaultStr>, body: RecordBody) {
        let Some(collection) = body.uri.collection().map(Nsid::into_static) else {
            return;
        };
        let Some(rkey) = body.uri.rkey().map(|r| r.convert::<DefaultStr>()) else {
            return;
        };
        let settlement = Settlement {
            source: body.uri.clone(),
            cid: body.cid.to_ipld().ok().map(ParsedCid::from),
            outcome: RecordOutcome::Indexed,
        };
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.derive(&collection, &rkey, &body.value);
            space.derived = Derived::default();
            if space
                .records
                .entry(collection)
                .or_default()
                .insert(rkey, Arc::new(body))
                .is_none()
            {
                space.count += 1;
            }
            self.settlements.settle(settlement);
        }
    }

    pub fn delete_record(
        &self,
        repo: &Did<DefaultStr>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) {
        let source = AtUri::<DefaultStr>::from_parts_owned(repo, collection, rkey);
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.underive(collection, rkey);
            space.derived = Derived::default();
            if let Some(tier) = space.records.get_mut(collection)
                && tier.remove(rkey).is_some()
            {
                space.count -= 1;
            }
            if let Ok(source) = source {
                self.settlements.settle(Settlement {
                    source,
                    cid: None,
                    outcome: RecordOutcome::Deleted,
                });
            }
        }
    }

    pub fn drop_space(&self, repo: &Did<DefaultStr>) {
        self.spaces.write().remove(repo);
    }

    pub fn origin(&self, repo: &Did<DefaultStr>) -> Option<Url> {
        self.spaces
            .read()
            .get(repo)
            .map(|space| space.origin.clone())
    }

    pub fn expired(&self, now: DateTime<Utc>) -> Vec<(Did<DefaultStr>, Url, DateTime<Utc>)> {
        self.spaces
            .read()
            .iter()
            .filter_map(|(repo, space)| {
                let expiry = space.expires_at.filter(|expiry| *expiry <= now)?;
                Some((repo.clone(), space.origin.clone(), expiry))
            })
            .collect()
    }

    pub fn sweep_expired(&self, now: DateTime<Utc>) -> Vec<Did<DefaultStr>> {
        let mut spaces = self.spaces.write();
        let expired: Vec<Did<DefaultStr>> = spaces
            .iter()
            .filter(|(_, space)| space.expires_at.is_some_and(|expiry| expiry <= now))
            .map(|(repo, _)| repo.clone())
            .collect();
        expired.iter().for_each(|repo| {
            spaces.remove(repo);
        });
        expired
    }

    pub fn reset_space(&self, repo: &Did<DefaultStr>) {
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.records.clear();
            space.count = 0;
            space.collaborators.clear();
            space.owner = None;
            space.slug = None;
            space.claimed = None;
            space.watermark = None;
            space.derived = Derived::default();
        }
    }

    pub fn past_record_limits(&self, repo: &Did<DefaultStr>) -> bool {
        let spaces = self.spaces.read();
        spaces
            .get(repo)
            .is_some_and(|space| space.count > MAX_RECORDS_PER_SPACE)
            || spaces.values().map(|space| space.count).sum::<usize>() > MAX_RECORDS_TOTAL
    }

    pub fn spaces_on(&self, host_url: &Url) -> Vec<Did<DefaultStr>> {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| space.origin == *host_url)
            .map(|(repo, _)| repo.clone())
            .collect()
    }

    pub fn space_dids(&self) -> Vec<Did<DefaultStr>> {
        self.spaces.read().keys().cloned().collect()
    }
}

/// what a request may ask of the index. every question says who is asking
#[derive(Clone, Default)]
pub struct PrivateReader(Arc<PrivateIndex>);

impl PrivateReader {
    pub fn permits(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        self.0.permits(repo, viewer)
    }

    pub fn syncing(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        self.0.syncing(repo, viewer)
    }

    pub fn refuses(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        self.0
            .spaces
            .read()
            .get(repo)
            .is_some_and(|space| space.member(viewer).is_none())
    }

    pub fn resolve(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<PrivateHit> {
        self.0.resolve(repo, viewer, collection, rkey)
    }

    pub fn repo_by_name(
        &self,
        owner: &Did<DefaultStr>,
        slug: &str,
        viewer: Option<&Did<DefaultStr>>,
    ) -> Option<Did<DefaultStr>> {
        self.0.repo_by_name(owner, slug, viewer)
    }

    pub fn records(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
    ) -> Option<Vec<Arc<RecordBody>>> {
        self.0.records(repo, viewer, collection)
    }

    pub fn derived<T: Any + Send + Sync>(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        build: impl FnOnce(Vec<Arc<RecordBody>>) -> T,
    ) -> Option<Arc<T>> {
        self.0.derived(repo, viewer, build)
    }

    pub fn watch(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        uri: &AtUri<DefaultStr>,
        cid: Option<ParsedCid>,
    ) -> Option<Watch> {
        self.0.watch(repo, viewer, uri, cid)
    }

    pub fn origin(&self, repo: &Did<DefaultStr>) -> Option<Url> {
        self.0.origin(repo)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::served::track_served;
    use bobbin_testkit::did;
    use bytes::Bytes;
    use jacquard_common::types::string::AtUri;

    const REPO: &str = "did:plc:reef";
    const OWNER: &str = "did:plc:nel";

    fn body(collection: &str, rkey: &str, value: serde_json::Value) -> RecordBody {
        RecordBody {
            uri: AtUri::<DefaultStr>::from_parts_owned(REPO, collection, rkey)
                .expect("AT-URI impl has seriously messed up"),
            cid: jacquard_common::types::string::Cid::new_owned(
                "bafyreibm4apufgtzs3h7sfpsgcgtgq4gscisstkhy5vp3t5ugprcofovgy".as_bytes(),
            )
            .unwrap(),
            value: Bytes::from(value.to_string()),
        }
    }

    #[test]
    fn no_going_over_the_limits_we_set() {
        let index = PrivateIndex::new();
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        for at in 0..=MAX_RECORDS_PER_SPACE {
            index.put_record(
                &did(REPO),
                body(
                    "org.tangled.track.ticket",
                    &format!("3zzzzzzzzzz{at:02}"),
                    serde_json::json!({"title": "many"}),
                ),
            );
        }
        assert!(index.past_record_limits(&did(REPO)));
        assert!(!index.past_record_limits(&did("did:plc:absent")));
    }

    async fn derive(index: &PrivateIndex, viewer: &str, builds: &AtomicUsize) -> Option<usize> {
        let read = async {
            index.derived(&did(REPO), Some(&did(viewer)), |records| {
                builds.fetch_add(1, Ordering::Relaxed);
                records.len()
            })
        };
        track_served(read).await.0.map(|count| *count)
    }

    #[tokio::test]
    async fn only_a_claimed_manifest_lets_anyone_in() {
        let index = PrivateIndex::new();
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "Cove"}});
        index.put_record(
            &did(REPO),
            body("org.tangled.repo.manifest", "self", manifest),
        );
        let collaborator = body(
            "org.tangled.graph.collaborator",
            "did:plc:squid",
            serde_json::json!({}),
        );
        index.put_record(&did(REPO), collaborator);
        let permits = |viewer: &str| {
            let viewer = did(viewer);
            let index = &index;
            async move {
                track_served(async move { index.permits(&did(REPO), Some(&viewer)) })
                    .await
                    .0
            }
        };
        assert!(!permits(OWNER).await);
        assert!(!permits("did:plc:squid").await);
        index.claim(&did(REPO), did(OWNER), "elsewhere".into());
        assert!(!permits(OWNER).await);
        index.claim(&did(REPO), did(OWNER), "cove".into());
        assert!(permits(OWNER).await);
        assert!(permits("did:plc:squid").await);
        assert!(!permits("did:plc:stranger").await);
        let renamed = serde_json::json!({"declaration": {"owner": OWNER, "name": "Reef"}});
        index.put_record(
            &did(REPO),
            body("org.tangled.repo.manifest", "self", renamed),
        );
        assert!(!permits(OWNER).await);
        index.reset_space(&did(REPO));
        index.put_record(
            &did(REPO),
            body(
                "org.tangled.repo.manifest",
                "self",
                serde_json::json!({"declaration": {"owner": OWNER, "name": "Cove"}}),
            ),
        );
        assert!(!permits(OWNER).await);
    }

    #[tokio::test]
    async fn a_copy_is_built_once_until_the_records_change() {
        let index = PrivateIndex::new();
        let builds = AtomicUsize::new(0);
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "cove"}});
        index.put_record(
            &did(REPO),
            body("org.tangled.repo.manifest", "self", manifest),
        );
        index.claim(&did(REPO), did(OWNER), "cove".into());
        assert_eq!(derive(&index, OWNER, &builds).await, Some(1));
        assert_eq!(derive(&index, OWNER, &builds).await, Some(1));
        assert_eq!(derive(&index, "did:plc:stranger", &builds).await, None);
        assert_eq!(builds.load(Ordering::Relaxed), 1);
        let ticket = serde_json::json!({"title": "kelp"});
        index.put_record(
            &did(REPO),
            body("org.tangled.track.ticket", "3kelp", ticket),
        );
        assert_eq!(derive(&index, OWNER, &builds).await, Some(2));
        assert_eq!(builds.load(Ordering::Relaxed), 2);
        index.drop_space(&did(REPO));
        assert_eq!(derive(&index, OWNER, &builds).await, None);
    }

    #[tokio::test]
    async fn a_member_hears_a_record_land_and_nobody_else_does() {
        let index = PrivateIndex::new();
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "cove"}});
        index.put_record(
            &did(REPO),
            body("org.tangled.repo.manifest", "self", manifest),
        );
        index.claim(&did(REPO), did(OWNER), "cove".into());
        let ticket = body("org.tangled.track.ticket", "3kelp", serde_json::json!({}));
        let uri = ticket.uri.clone();
        let cid = ticket.cid.to_ipld().ok().map(ParsedCid::from);
        let (index, uri) = (&index, &uri);
        let watch = |viewer: &str| {
            let viewer = did(viewer);
            track_served(async move { index.watch(&did(REPO), Some(&viewer), uri, cid) })
        };
        assert!(watch("did:plc:stranger").await.0.is_none());
        let Some(Watch::Waiting(_waiting, landed)) = watch(OWNER).await.0 else {
            panic!("the record hasn't landed yet");
        };
        index.put_record(&did(REPO), ticket);
        assert_eq!(landed.await.unwrap().outcome, RecordOutcome::Indexed);
        let Some(Watch::Settled(held)) = watch(OWNER).await.0 else {
            panic!("the space holds the record");
        };
        assert_eq!(held.cid, cid);
        assert!(watch("did:plc:stranger").await.0.is_none());
    }
}
