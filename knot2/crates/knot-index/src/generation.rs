use std::marker::PhantomData;

use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Generation<Of>(u64, PhantomData<Of>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OfIndex {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OfGrants {}

pub type IndexGeneration = Generation<OfIndex>;
pub type GrantGeneration = Generation<OfGrants>;

impl<Of> Generation<Of> {
    pub(crate) const fn new(value: u64) -> Self {
        Self(value, PhantomData)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

pub(crate) struct Counter<Of>(watch::Sender<Generation<Of>>);

impl<Of: Copy> Counter<Of> {
    fn new() -> Self {
        Self(watch::Sender::new(Generation::new(0)))
    }

    pub(crate) fn get(&self) -> Generation<Of> {
        *self.0.borrow()
    }

    pub(crate) fn changes(&self) -> watch::Receiver<Generation<Of>> {
        self.0.subscribe()
    }

    fn bump(&self) {
        self.0
            .send_modify(|now| *now = Generation::new(now.get() + 1));
    }
}

pub(crate) struct Generations {
    pub(crate) index: Counter<OfIndex>,
    pub(crate) grant: Counter<OfGrants>,
}

impl Generations {
    pub(crate) fn new() -> Self {
        Self {
            index: Counter::new(),
            grant: Counter::new(),
        }
    }

    pub(crate) fn bump_index(&self) {
        self.index.bump();
    }

    pub(crate) fn bump_grant(&self) {
        self.grant.bump();
        self.index.bump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_bump_moves_both_generations_and_an_index_bump_only_one() {
        let generations = Generations::new();
        let mut index = generations.index.changes();
        let mut grant = generations.grant.changes();
        generations.bump_grant();
        assert_eq!(generations.index.get(), IndexGeneration::new(1));
        assert_eq!(generations.grant.get(), GrantGeneration::new(1));
        assert!(index.has_changed().unwrap() && grant.has_changed().unwrap());
        index.mark_unchanged();
        grant.mark_unchanged();

        generations.bump_index();
        assert_eq!(generations.index.get(), IndexGeneration::new(2));
        assert_eq!(
            generations.grant.get(),
            GrantGeneration::new(1),
            "an index bump on its own leaves who may push alone"
        );
        assert!(index.has_changed().unwrap());
        assert!(!grant.has_changed().unwrap());
    }
}
