use knot_atproto::Authenticated;
use knot_types::AccountDid;

// who is asking. the only ways in are a verified service jwt or ssh naming a key's account, never a bare did
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer(Option<AccountDid>);

impl Viewer {
    pub fn anonymous() -> Self {
        Self(None)
    }

    pub fn account(&self) -> Option<&AccountDid> {
        self.0.as_ref()
    }

    // `check-no-forged-viewer` keeps this out of everything but knot-ssh's exec
    pub fn ssh_identified(account: AccountDid) -> Self {
        Self(Some(account))
    }
}

#[cfg(test)]
impl Viewer {
    pub(crate) fn of(account: AccountDid) -> Self {
        Self(Some(account))
    }
}

impl From<Authenticated> for Viewer {
    fn from(proof: Authenticated) -> Self {
        Self(Some(proof.into_did()))
    }
}
