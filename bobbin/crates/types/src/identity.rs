use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::Handle;

pub trait IdentitySink: Send + Sync {
    fn identity_changed(
        &self,
        did: &Did<DefaultStr>,
        previous_handle: Option<&Handle<DefaultStr>>,
        handle: &Handle<DefaultStr>,
    );

    fn identity_removed(&self, did: &Did<DefaultStr>, previous_handle: Option<&Handle<DefaultStr>>);
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NoopIdentitySink;

impl IdentitySink for NoopIdentitySink {
    fn identity_changed(
        &self,
        _did: &Did<DefaultStr>,
        _previous_handle: Option<&Handle<DefaultStr>>,
        _handle: &Handle<DefaultStr>,
    ) {
    }

    fn identity_removed(
        &self,
        _did: &Did<DefaultStr>,
        _previous_handle: Option<&Handle<DefaultStr>>,
    ) {
    }
}
