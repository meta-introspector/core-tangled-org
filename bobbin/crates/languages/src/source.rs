use std::future::Future;
use std::pin::Pin;

use gix_hash::ObjectId;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;

pub type SourceFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait LanguageSource: Send + Sync {
    fn languages<'a>(&'a self, repo: &'a Did, commit: ObjectId) -> SourceFuture<'a, Fetched>;
}

#[derive(Debug)]
pub enum Fetched {
    Languages(Vec<(SmolStr, i64)>),
    NotReady(SmolStr),
    Failed(String),
}
