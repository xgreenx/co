//! What a judge has said of the texts it met: a page asks for the same ones again and again.

use std::{
    collections::HashMap,
    sync::Mutex,
};

use co_core::{
    Repo,
    Whole as _,
};
use sha2::{
    Digest as _,
    Sha256,
};

/// The most answers kept, an entry of about 40 bytes each. It has to pass twice what a page asks for with every task
/// opened: fewer would go in the middle of an answer, and the next ask would find none.
const MOST: usize = 32_768;

/// The texts judged together and the repositories they were judged for. A SHA-256: a second text with the key of the
/// first would get its answer, and show what is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Judged([u8; 32]);

impl Judged {
    pub(crate) fn of(texts: &[&str], repos: &[Repo]) -> Judged {
        let mut sum = Sha256::new();
        sum.update(repos.len().to_le_bytes());
        for part in repos.iter().map(Repo::as_str).chain(texts.iter().copied()) {
            sum.update(part.len().to_le_bytes());
            sum.update(part);
        }
        Judged(sum.finalize().into())
    }
}

/// The answers to one question of a judge, which are its own: another list makes another judge.
#[derive(Debug)]
pub(crate) struct Answers<A>(Mutex<HashMap<Judged, A>>);

impl<A> Default for Answers<A> {
    fn default() -> Answers<A> {
        Answers(Mutex::default())
    }
}

impl<A: Copy> Answers<A> {
    /// The answer for `judged`, asked of `judge` the first time.
    pub(crate) fn of(&self, judged: Judged, judge: impl FnOnce() -> A) -> A {
        let kept = self.0.lock().whole().get(&judged).copied();
        kept.unwrap_or_else(|| {
            let answer = judge();
            let mut answers = self.0.lock().whole();
            if answers.len() >= MOST {
                answers.clear();
            }
            answers.insert(judged, answer);
            answer
        })
    }
}
