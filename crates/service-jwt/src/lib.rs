mod check;
pub mod link;
mod mint;
mod request;
mod token;

pub use check::{Audience, CheckError, Checks, Expect, JtiRule, MethodRule, Passed};
pub use mint::{Bound, Claims, Jti, Reserved, Sign, mint, sign};
#[cfg(feature = "axum")]
pub use request::Presented;
pub use request::{bearer_of, link_of};
pub use token::{
    BadSignature, Header, KeyError, Malformed, Standard, Token, Verified, key_from_multibase,
};

pub mod names {
    pub const REPOS: &str = "repos";
    pub const REF: &str = "ref";
    pub const LINK_PARAM: &str = "token";
}
