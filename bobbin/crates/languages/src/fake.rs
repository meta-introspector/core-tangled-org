use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use parking_lot::Mutex;

use crate::source::{Fetched, LanguageSource, Page, SourceFuture};

pub(crate) fn did(name: &str) -> Did {
    Did::new_owned(format!("did:plc:{name}")).expect("test did is valid")
}

pub(crate) fn oid(digit: char) -> ObjectId {
    ObjectId::from_hex(digit.to_string().repeat(40).as_bytes()).expect("test oid is valid")
}

#[derive(Default)]
pub(crate) struct Scripted {
    pages: Mutex<Vec<Result<Page, String>>>,
    answers: Mutex<Vec<Fetched>>,
    asked: Mutex<Vec<(Did, ObjectId)>>,
    cursors: Mutex<Vec<Option<String>>>,
}

impl Scripted {
    pub(crate) fn answering(answers: Vec<Fetched>) -> Self {
        Self::paging(vec![], answers)
    }

    pub(crate) fn paging(pages: Vec<Result<Page, String>>, answers: Vec<Fetched>) -> Self {
        Self {
            pages: Mutex::new(pages.into_iter().rev().collect()),
            answers: Mutex::new(answers.into_iter().rev().collect()),
            ..Self::default()
        }
    }

    pub(crate) fn asked(&self) -> Vec<(Did, ObjectId)> {
        self.asked.lock().clone()
    }

    pub(crate) fn cursors(&self) -> Vec<Option<String>> {
        self.cursors.lock().clone()
    }
}

impl LanguageSource for Scripted {
    fn page<'a>(
        &'a self,
        cursor: Option<&'a str>,
        _limit: usize,
    ) -> SourceFuture<'a, Result<Page, String>> {
        self.cursors.lock().push(cursor.map(str::to_owned));
        let page = self
            .pages
            .lock()
            .pop()
            .unwrap_or_else(|| Err("unscripted".into()));
        Box::pin(async move { page })
    }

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
