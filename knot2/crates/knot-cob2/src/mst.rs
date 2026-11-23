use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};

use bytes::Bytes;
use cid::Cid;
use jacquard_common::SmolStr;
use jacquard_repo::mst::util::layer_for_key;
use jacquard_repo::mst::{NodeData, TreeEntry, VerifiedWriteOp};

use crate::dag_cbor_cid;

#[derive(Clone, Default)]
pub struct Tree {
    root: Link,
}

type Link = Option<Arc<Node>>;

#[derive(Clone)]
struct Node {
    layer: usize,
    left: Link,
    entries: Vec<Entry>,
    encoded: OnceLock<(Cid, Bytes)>,
}

#[derive(Clone)]
struct Entry {
    key: SmolStr,
    value: Cid,
    right: Link,
}

#[derive(Debug)]
pub struct Mismatch {
    pub key: SmolStr,
    pub found: Option<Cid>,
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.found {
            Some(found) => write!(
                f,
                "MST key {} is at {found}, not the expected CID",
                self.key
            ),
            None => write!(f, "MST key {} is absent, not the expected CID", self.key),
        }
    }
}

impl Tree {
    pub fn get(&self, key: &str) -> Option<Cid> {
        let mut link = &self.root;
        while let Some(node) = link {
            let at = node.position(key);
            match node.entries.get(at) {
                Some(entry) if entry.key == key => return Some(entry.value),
                _ => link = node.slot(at),
            }
        }
        None
    }

    pub fn write(&mut self, op: &VerifiedWriteOp) -> Result<(), Mismatch> {
        let (key, prev) = match op {
            VerifiedWriteOp::Create { key, .. } => (key, None),
            VerifiedWriteOp::Update { key, prev, .. } | VerifiedWriteOp::Delete { key, prev } => {
                (key, Some(*prev))
            }
        };
        let found = self.get(key);
        if found != prev {
            return Err(Mismatch {
                key: key.clone(),
                found,
            });
        }
        match op {
            VerifiedWriteOp::Create { key, cid } | VerifiedWriteOp::Update { key, cid, .. } => {
                self.insert(key, *cid)
            }
            VerifiedWriteOp::Delete { key, .. } => self.remove(key),
        }
        Ok(())
    }

    fn insert(&mut self, key: &SmolStr, value: Cid) {
        let layer = layer_for_key(key);
        let mut root = self.root.take();
        while let Some(under) = root.take_if(|under| under.layer < layer) {
            root = Some(Arc::new(Node::new(
                under.layer + 1,
                Some(under),
                Vec::new(),
            )));
        }
        let at = root.as_ref().map_or(layer, |root| root.layer);
        self.root = Some(insert(root, at, key, value));
    }

    fn remove(&mut self, key: &str) {
        let mut root = remove(self.root.take(), key);
        while let Some(only) = root.take_if(|node| node.entries.is_empty()) {
            root = only.left.clone();
        }
        self.root = root;
    }

    pub fn root(&self) -> Cid {
        match &self.root {
            Some(node) => node.encoded().0,
            None => empty_node().0,
        }
    }

    pub fn leaves(&self) -> Vec<(SmolStr, Cid)> {
        let mut leaves = Vec::new();
        visit_leaves(&self.root, &mut |entry| {
            leaves.push((entry.key.clone(), entry.value))
        });
        leaves
    }

    pub fn range(
        &self,
        start: &str,
        end: &str,
        limit: usize,
        reverse: bool,
    ) -> Vec<(SmolStr, Cid)> {
        let mut found = Vec::new();
        range(
            &self.root,
            (None, None),
            start,
            end,
            limit,
            reverse,
            &mut found,
        );
        found
    }

    pub fn nodes(&self) -> BTreeMap<Cid, Bytes> {
        let mut nodes = BTreeMap::new();
        match &self.root {
            Some(root) => visit_nodes(root, &mut |_| true, &mut nodes),
            None => {
                let (cid, bytes) = empty_node();
                nodes.insert(cid, bytes);
            }
        }
        nodes
    }

    pub fn nodes_not_in(&self, before: &Tree) -> BTreeMap<Cid, Bytes> {
        let old: HashSet<Cid> = before.nodes().into_keys().collect();
        let mut nodes = BTreeMap::new();
        match &self.root {
            Some(root) => visit_nodes(root, &mut |cid| !old.contains(cid), &mut nodes),
            None => {
                let (cid, bytes) = empty_node();
                if !old.contains(&cid) {
                    nodes.insert(cid, bytes);
                }
            }
        }
        nodes
    }

    pub fn add_path(&self, key: &str, blocks: &mut BTreeMap<Cid, Bytes>) {
        let Some(root) = &self.root else {
            let (cid, bytes) = empty_node();
            blocks.insert(cid, bytes);
            return;
        };
        let mut link = Some(root);
        while let Some(node) = link {
            let (cid, bytes) = node.encoded();
            blocks.insert(*cid, bytes.clone());
            let at = node.position(key);
            if node.entries.get(at).is_some_and(|entry| entry.key == key) {
                return;
            }
            link = node.slot(at).as_ref();
        }
    }

    pub fn neighbours(&self, key: &str) -> (Option<SmolStr>, Option<SmolStr>) {
        (below(&self.root, key), above(&self.root, key))
    }
}

impl Node {
    fn new(layer: usize, left: Link, entries: Vec<Entry>) -> Self {
        Self {
            layer,
            left,
            entries,
            encoded: OnceLock::new(),
        }
    }

    fn position(&self, key: &str) -> usize {
        self.entries
            .partition_point(|entry| entry.key.as_str() < key)
    }

    fn slot(&self, at: usize) -> &Link {
        match at.checked_sub(1) {
            None => &self.left,
            Some(before) => &self.entries[before].right,
        }
    }

    fn slot_mut(&mut self, at: usize) -> &mut Link {
        match at.checked_sub(1) {
            None => &mut self.left,
            Some(before) => &mut self.entries[before].right,
        }
    }

    fn kept(self) -> Link {
        (self.left.is_some() || !self.entries.is_empty()).then(|| Arc::new(self))
    }

    fn encoded(&self) -> &(Cid, Bytes) {
        self.encoded.get_or_init(|| {
            let mut previous: &str = "";
            let entries = self
                .entries
                .iter()
                .map(|entry| {
                    let shared = previous
                        .bytes()
                        .zip(entry.key.bytes())
                        .take_while(|(a, b)| a == b)
                        .count()
                        // a shorter prefix still decodes to the same key
                        .min(usize::from(u8::MAX));
                    previous = &entry.key;
                    TreeEntry {
                        key_suffix: Bytes::copy_from_slice(&entry.key.as_bytes()[shared..]),
                        prefix_len: u8::try_from(shared).expect("capped at u8::MAX"),
                        tree: entry.right.as_ref().map(|right| right.encoded().0),
                        value: entry.value,
                    }
                })
                .collect();
            encode(&NodeData {
                left: self.left.as_ref().map(|left| left.encoded().0),
                entries,
            })
        })
    }
}

fn edit(node: &mut Arc<Node>) -> &mut Node {
    let node = Arc::make_mut(node);
    node.encoded = OnceLock::new();
    node
}

fn encode(data: &NodeData) -> (Cid, Bytes) {
    let bytes = serde_ipld_dagcbor::to_vec(data).expect("an MST node encodes");
    (dag_cbor_cid(&bytes), bytes.into())
}

fn empty_node() -> (Cid, Bytes) {
    encode(&NodeData {
        left: None,
        entries: Vec::new(),
    })
}

fn insert(link: Link, layer: usize, key: &SmolStr, value: Cid) -> Arc<Node> {
    let mut node = link.unwrap_or_else(|| Arc::new(Node::new(layer, None, Vec::new())));
    let editing = edit(&mut node);
    let at = editing.position(key);
    if layer_for_key(key) < layer {
        let below = editing.slot_mut(at).take();
        *editing.slot_mut(at) = Some(insert(below, layer - 1, key, value));
    } else if let Some(entry) = editing
        .entries
        .get_mut(at)
        .filter(|entry| entry.key == *key)
    {
        entry.value = value;
    } else {
        let (lower, higher) = split(editing.slot_mut(at).take(), key);
        *editing.slot_mut(at) = lower;
        editing.entries.insert(
            at,
            Entry {
                key: key.clone(),
                value,
                right: higher,
            },
        );
    }
    node
}

fn split(link: Link, key: &str) -> (Link, Link) {
    let Some(node) = link else {
        return (None, None);
    };
    let at = node.position(key);
    let (lower_middle, higher_middle) = split(node.slot(at).clone(), key);
    let mut lower = Node::new(node.layer, node.left.clone(), node.entries[..at].to_vec());
    *lower.slot_mut(at) = lower_middle;
    let higher = Node::new(node.layer, higher_middle, node.entries[at..].to_vec());
    (lower.kept(), higher.kept())
}

fn merge(lower: Link, higher: Link) -> Link {
    let (mut lower, higher) = match (lower, higher) {
        (Some(lower), Some(higher)) => (lower, higher),
        (lower, higher) => return lower.or(higher),
    };
    let editing = edit(&mut lower);
    let last = editing.entries.len();
    let seam = merge(editing.slot_mut(last).take(), higher.left.clone());
    *editing.slot_mut(last) = seam;
    editing.entries.extend(higher.entries.iter().cloned());
    Some(lower)
}

fn remove(link: Link, key: &str) -> Link {
    let mut node = link?;
    let editing = edit(&mut node);
    let at = editing.position(key);
    match editing.entries.get(at) {
        Some(entry) if entry.key == key => {
            let removed = editing.entries.remove(at);
            let joined = merge(editing.slot_mut(at).take(), removed.right);
            *editing.slot_mut(at) = joined;
        }
        _ => {
            let below = editing.slot_mut(at).take();
            *editing.slot_mut(at) = remove(below, key);
        }
    }
    Arc::unwrap_or_clone(node).kept()
}

fn below(link: &Link, key: &str) -> Option<SmolStr> {
    let node = link.as_ref()?;
    let at = node.position(key);
    below(node.slot(at), key).or_else(|| {
        at.checked_sub(1)
            .map(|before| node.entries[before].key.clone())
    })
}

fn above(link: &Link, key: &str) -> Option<SmolStr> {
    let node = link.as_ref()?;
    let at = node
        .entries
        .partition_point(|entry| entry.key.as_str() <= key);
    above(node.slot(at), key).or_else(|| node.entries.get(at).map(|entry| entry.key.clone()))
}

fn visit_leaves(link: &Link, visit: &mut impl FnMut(&Entry)) {
    let Some(node) = link else { return };
    visit_leaves(&node.left, visit);
    for entry in &node.entries {
        visit(entry);
        visit_leaves(&entry.right, visit);
    }
}

fn visit_nodes(
    node: &Node,
    wanted: &mut impl FnMut(&Cid) -> bool,
    into: &mut BTreeMap<Cid, Bytes>,
) {
    let (cid, bytes) = node.encoded();
    if !wanted(cid) {
        return;
    }
    into.insert(*cid, bytes.clone());
    for child in std::iter::once(&node.left)
        .chain(node.entries.iter().map(|entry| &entry.right))
        .flatten()
    {
        visit_nodes(child, wanted, into);
    }
}

fn range(
    link: &Link,
    bounds: (Option<&str>, Option<&str>),
    start: &str,
    end: &str,
    limit: usize,
    reverse: bool,
    found: &mut Vec<(SmolStr, Cid)>,
) {
    let Some(node) = link else { return };
    let (lowest, highest) = bounds;
    if lowest.is_some_and(|lowest| lowest >= end) || highest.is_some_and(|highest| highest <= start)
    {
        return;
    }
    let count = node.entries.len();
    let slot_bounds = |at: usize| {
        (
            at.checked_sub(1)
                .map(|before| node.entries[before].key.as_str())
                .or(lowest),
            node.entries
                .get(at)
                .map(|entry| entry.key.as_str())
                .or(highest),
        )
    };
    // Slot `at` precedes entry `at`; reversed, entry `at` precedes slot `at`.
    let order: Box<dyn Iterator<Item = usize>> = if reverse {
        Box::new((0..=count).rev())
    } else {
        Box::new(0..=count)
    };
    for at in order {
        if found.len() >= limit {
            return;
        }
        let entry = node
            .entries
            .get(at)
            .filter(|entry| start <= entry.key.as_str() && entry.key.as_str() < end);
        if reverse && let Some(entry) = entry {
            found.push((entry.key.clone(), entry.value));
        }
        range(
            node.slot(at),
            slot_bounds(at),
            start,
            end,
            limit,
            reverse,
            found,
        );
        if !reverse
            && found.len() < limit
            && let Some(entry) = entry
        {
            found.push((entry.key.clone(), entry.value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_repo::{MemoryBlockStore, Mst};
    use std::ops::Bound::{Excluded, Included, Unbounded};

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, bound: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % bound
        }
    }

    fn keys() -> Vec<SmolStr> {
        let mut keys: Vec<SmolStr> = ["a.b", "a.b.c", "z.y"]
            .iter()
            .flat_map(|collection| (0..120).map(move |n| format_key(collection, n)))
            .collect();
        for depth in 1..=3 {
            keys.extend(
                (0..)
                    .map(|n| format_key("deep", n))
                    .filter(|key| layer_for_key(key) == depth)
                    .take(4),
            );
        }
        keys
    }

    fn format_key(collection: &str, n: u64) -> SmolStr {
        SmolStr::new(format!("{collection}/3k{n:011}"))
    }

    fn op(key: &SmolStr, prev: Option<Cid>, cid: Option<Cid>) -> Option<VerifiedWriteOp> {
        let key = key.clone();
        match (prev, cid) {
            (None, Some(cid)) => Some(VerifiedWriteOp::Create { key, cid }),
            (Some(prev), Some(cid)) => Some(VerifiedWriteOp::Update { key, cid, prev }),
            (Some(prev), None) => Some(VerifiedWriteOp::Delete { key, prev }),
            (None, None) => None,
        }
    }

    fn value(n: u64) -> Cid {
        dag_cbor_cid(&n.to_be_bytes())
    }

    async fn jacquard(model: &BTreeMap<SmolStr, Cid>) -> (Cid, BTreeMap<Cid, Bytes>) {
        let mut tree = Mst::new(Arc::new(MemoryBlockStore::new()));
        for (key, cid) in model {
            tree = tree.add(key, *cid).await.unwrap();
        }
        tree.collect_blocks().await.unwrap()
    }

    fn check_reads(tree: &Tree, model: &BTreeMap<SmolStr, Cid>, keys: &[SmolStr]) {
        assert_eq!(
            tree.leaves(),
            model
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect::<Vec<_>>()
        );
        for key in keys {
            assert_eq!(tree.get(key), model.get(key).copied(), "get {key}");
            let below = model
                .range::<str, _>((Unbounded, Excluded(key.as_str())))
                .next_back()
                .map(|(k, _)| k.clone());
            let above = model
                .range::<str, _>((Excluded(key.as_str()), Unbounded))
                .next()
                .map(|(k, _)| k.clone());
            assert_eq!(tree.neighbours(key), (below, above), "neighbours of {key}");
        }
        for (start, end) in [
            ("a.b/", "a.b0"),
            ("a.b.c/3k00000000050", "a.b.c0"),
            ("", "zz"),
        ] {
            for (limit, reverse) in [
                (usize::MAX, false),
                (usize::MAX, true),
                (7, false),
                (7, true),
            ] {
                let mut expected: Vec<_> = model
                    .range::<str, _>((Included(start), Excluded(end)))
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();
                if reverse {
                    expected.reverse();
                }
                expected.truncate(limit);
                assert_eq!(
                    tree.range(start, end, limit, reverse),
                    expected,
                    "{start}..{end}"
                );
            }
        }
    }

    #[tokio::test]
    async fn random_writes_build_the_tree_jacquard_builds() {
        let keys = keys();
        for seed in 1..=6_u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut tree = Tree::default();
            let mut model = BTreeMap::new();
            for round in 0..12 {
                let snapshot = (tree.clone(), tree.root(), model.clone());
                for _ in 0..40 {
                    let key = &keys[rng.below(keys.len() as u64) as usize];
                    let prev = model.get(key).copied();
                    let next = (rng.below(3) != 0).then(|| value(rng.below(1000)));
                    if let Some(op) = op(key, prev, next) {
                        tree.write(&op).unwrap();
                    }
                    match next {
                        Some(cid) => model.insert(key.clone(), cid),
                        None => model.remove(key),
                    };
                }
                let (root, nodes) = jacquard(&model).await;
                assert_eq!(tree.root(), root, "seed {seed} round {round}");
                assert_eq!(tree.nodes(), nodes, "seed {seed} round {round}");
                check_reads(&tree, &model, &keys);
                let (before, before_root, before_model) = snapshot;
                assert_eq!(before.root(), before_root, "a clone keeps its tree");
                assert_eq!(before.leaves().len(), before_model.len());
                let fresh = tree.nodes_not_in(&before);
                let old = before.nodes();
                assert!(fresh.keys().all(|cid| !old.contains_key(cid)));
                assert!(
                    nodes
                        .keys()
                        .all(|cid| fresh.contains_key(cid) || old.contains_key(cid)),
                    "every node is either new or the old tree's"
                );
            }
        }
    }

    #[tokio::test]
    async fn an_empty_tree_has_jacquards_empty_root() {
        let (root, nodes) = jacquard(&BTreeMap::new()).await;
        assert_eq!(Tree::default().root(), root);
        assert_eq!(Tree::default().nodes(), nodes);
        let mut tree = Tree::default();
        let key = format_key("a.b", 1);
        tree.write(&op(&key, None, Some(value(1))).unwrap())
            .unwrap();
        tree.write(&op(&key, Some(value(1)), None).unwrap())
            .unwrap();
        assert_eq!(tree.root(), root, "deleting the last key empties the tree");
    }

    #[test]
    fn a_write_against_the_wrong_value_is_refused() {
        let mut tree = Tree::default();
        let key = format_key("a.b", 1);
        assert!(
            tree.write(&op(&key, Some(value(1)), None).unwrap())
                .is_err()
        );
        tree.write(&op(&key, None, Some(value(1))).unwrap())
            .unwrap();
        assert!(
            tree.write(&op(&key, None, Some(value(2))).unwrap())
                .is_err()
        );
        assert_eq!(tree.get(&key), Some(value(1)));
    }

    #[test]
    fn a_path_proves_presence_and_absence() {
        let mut tree = Tree::default();
        for n in 0..200 {
            tree.write(&op(&format_key("a.b", n), None, Some(value(n))).unwrap())
                .unwrap();
        }
        let nodes = tree.nodes();
        for key in [format_key("a.b", 17), format_key("a.b", 1000)] {
            let mut path = BTreeMap::new();
            tree.add_path(&key, &mut path);
            assert!(path.contains_key(&tree.root()));
            assert!(path.keys().all(|cid| nodes.contains_key(cid)));
        }
    }
}
