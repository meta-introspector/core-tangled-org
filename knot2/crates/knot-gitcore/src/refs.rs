use knot_types::RefName;

pub const RESERVED_PREFIX: &str = "refs/cobs/";
pub const CHECKPOINT_PREFIX: &str = "refs/cob-checkpoints/";
pub const HIDDEN_PREFIX: &str = "refs/hidden/";
pub const HEADS_PREFIX: &str = "refs/heads/";
pub const TAGS_PREFIX: &str = "refs/tags/";

pub fn is_reserved(name: &RefName) -> bool {
    screens_reserved(name.as_str())
}

pub fn screens_reserved(raw: &str) -> bool {
    raw.starts_with(RESERVED_PREFIX) || raw.starts_with(CHECKPOINT_PREFIX)
}

pub fn is_hidden(name: &RefName) -> bool {
    name.as_str().starts_with(HIDDEN_PREFIX)
}

pub fn is_branch(name: &RefName) -> bool {
    name.as_str().starts_with(HEADS_PREFIX)
}

pub fn is_public_ref(name: &RefName) -> bool {
    !is_reserved(name) && !is_hidden(name)
}
