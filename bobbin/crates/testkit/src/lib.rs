pub mod car;

use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::handle::Handle;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;

pub fn did(s: &str) -> Did<DefaultStr> {
    Did::new_owned(s).unwrap()
}

pub fn nsid(s: &str) -> Nsid<DefaultStr> {
    Nsid::new_owned(s).unwrap()
}

pub fn rkey(s: &str) -> Rkey<DefaultStr> {
    Rkey::new_owned(s).unwrap()
}

pub fn handle(s: &str) -> Handle<DefaultStr> {
    Handle::new_owned(s).unwrap()
}

pub fn at(s: &str) -> AtUri<DefaultStr> {
    AtUri::new_owned(s).unwrap()
}
