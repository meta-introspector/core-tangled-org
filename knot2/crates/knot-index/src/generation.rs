use std::marker::PhantomData;

use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Generation<Of>(u64, PhantomData<Of>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OfGrants {}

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
    pub(crate) grant: Counter<OfGrants>,
}

impl Generations {
    pub(crate) fn new() -> Self {
        Self {
            grant: Counter::new(),
        }
    }

    pub(crate) fn bump_grant(&self) {
        self.grant.bump();
    }
}
