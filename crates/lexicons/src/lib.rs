extern crate alloc;

#[allow(non_snake_case, unused_imports)]
#[allow(
    clippy::absurd_extreme_comparisons,
    clippy::collapsible_if,
    clippy::len_zero,
    clippy::manual_strip,
    clippy::needless_update,
    clippy::new_ret_no_self,
    clippy::new_without_default,
    clippy::should_implement_trait,
    clippy::type_complexity
)]
#[rustfmt::skip]
mod _lex {
    include!(concat!(env!("OUT_DIR"), "/_lex_root.rs"));
}

pub use _lex::*;

include!(concat!(env!("OUT_DIR"), "/record_collections.rs"));

#[cfg(feature = "org_tangled")]
mod temp_track;
