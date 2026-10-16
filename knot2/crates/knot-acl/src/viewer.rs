use knot_atproto::Authenticated;
use knot_types::{AccountDid, OfferedKey, UnixSeconds};

// only a verified jwt or an ssh login makes one and never a bare did
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer(Who);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Who {
    Anonymous,
    Account(AccountDid, UnixSeconds),
    // a key only proves possession and anyone can publish it so each repo decides who it means
    Key(OfferedKey, UnixSeconds),
}

impl Viewer {
    pub fn anonymous() -> Self {
        Self(Who::Anonymous)
    }

    // `check-no-forged-viewer` fails if anything but knot-ssh's exec calls this
    pub fn ssh_identified(account: AccountDid, now: UnixSeconds) -> Self {
        Self(Who::Account(account, now))
    }

    pub fn ssh_offered(key: OfferedKey, now: UnixSeconds) -> Self {
        Self(Who::Key(key, now))
    }

    pub fn account(&self) -> Option<&AccountDid> {
        match &self.0 {
            Who::Account(account, _) => Some(account),
            Who::Anonymous | Who::Key(..) => None,
        }
    }

    pub(crate) fn who(&self) -> &Who {
        &self.0
    }
}

#[cfg(test)]
impl Viewer {
    pub(crate) fn of(account: AccountDid) -> Self {
        Self(Who::Account(account, UnixSeconds::new(0)))
    }

    pub(crate) fn keyed(key: OfferedKey, now: UnixSeconds) -> Self {
        Self::ssh_offered(key, now)
    }
}

impl From<Authenticated> for Viewer {
    fn from(proof: Authenticated) -> Self {
        let verified_at = proof.verified_at();
        Self(Who::Account(proof.into_did(), verified_at))
    }
}
