use std::cmp::Ordering;

use gix_object::tree::EntryRef;
use gix_object::{TreeRefIter, decode};

pub enum TreeEntries {
    Current,
    Both,
}

pub enum ComparedEntry<'a> {
    Same(EntryRef<'a>),
    Changed(EntryRef<'a>),
}

impl TreeEntries {
    /// merge in git tree order, omitting entries unique to the parent
    pub fn compare<'a>(
        self,
        current: &'a [u8],
        parent: &'a [u8],
        hash: gix_hash::Kind,
    ) -> impl Iterator<Item = Result<ComparedEntry<'a>, decode::Error>> {
        let mut current = TreeRefIter::from_bytes(current, hash).peekable();
        let mut parent = TreeRefIter::from_bytes(parent, hash).peekable();
        std::iter::from_fn(move || {
            loop {
                if matches!(self, Self::Current) && current.peek().is_none() {
                    return None;
                }
                let order = match (current.peek(), parent.peek()) {
                    (Some(Ok(a)), Some(Ok(b))) => a.cmp(b),
                    (Some(Err(_)), _) | (Some(_), None) => Ordering::Less,
                    (_, Some(_)) => Ordering::Greater,
                    (None, None) => return None,
                };
                let (a, b) = match order {
                    Ordering::Less => (current.next(), None),
                    Ordering::Equal => (current.next(), parent.next()),
                    Ordering::Greater => (None, parent.next()),
                };
                return match (a, b) {
                    (Some(Ok(a)), Some(Ok(b))) if a == b => Some(Ok(ComparedEntry::Same(a))),
                    (None, Some(Ok(_))) if matches!(self, Self::Current) => continue,
                    (Some(entry), _) | (_, Some(entry)) => Some(entry.map(ComparedEntry::Changed)),
                    (None, None) => None,
                };
            }
        })
    }
}
