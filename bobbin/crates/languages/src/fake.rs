use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use parking_lot::Mutex;

use crate::source::{Fetched, LanguageSource, SourceFuture};

pub(crate) fn did(name: &str) -> Did {
    Did::new_owned(format!("did:plc:{name}")).expect("test did is valid")
}

pub(crate) fn oid(digit: char) -> ObjectId {
    ObjectId::from_hex(digit.to_string().repeat(40).as_bytes()).expect("test oid is valid")
}

#[derive(Default)]
pub(crate) struct Scripted {
    answers: Mutex<Vec<Fetched>>,
    asked: Mutex<Vec<(Did, ObjectId)>>,
}

impl Scripted {
    pub(crate) fn answering(answers: Vec<Fetched>) -> Self {
        Self {
            answers: Mutex::new(answers.into_iter().rev().collect()),
            ..Self::default()
        }
    }

    pub(crate) fn asked(&self) -> Vec<(Did, ObjectId)> {
        self.asked.lock().clone()
    }
}

impl LanguageSource for Scripted {
    fn languages<'a>(&'a self, repo: &'a Did, commit: ObjectId) -> SourceFuture<'a, Fetched> {
        self.asked.lock().push((repo.clone(), commit));
        let answer = self
            .answers
            .lock()
            .pop()
            .unwrap_or_else(|| Fetched::Failed("unscripted".into()));
        Box::pin(async move { answer })
    }
}
