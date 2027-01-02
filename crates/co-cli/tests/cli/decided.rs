//! What the owner decided, as the tests' stores hold it.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::Path,
};

use co_ledger::decisions::{
    Decision,
    Ends,
    Level,
    Reach,
};
use co_store::log::LogRow as _;

/// The folder of a store.
pub(crate) trait Decides {
    /// Has it hold a decision for the whole company under each of `ids`, which names no request.
    fn decided(&self, ids: &[&str]) -> Result<(), Box<dyn Error>> {
        let mut decisions = Vec::new();
        for id in ids {
            decisions.push((*id, Reach::of(Level::Company, Ends::Replaced)?));
        }
        self.decided_for(decisions)
    }

    /// The same, each decision for what its reach names.
    fn decided_for(&self, decisions: Vec<(&str, Reach)>) -> Result<(), Box<dyn Error>>;
}

impl Decides for Path {
    fn decided_for(&self, decisions: Vec<(&str, Reach)>) -> Result<(), Box<dyn Error>> {
        let mut lines = String::new();
        for (id, reach) in decisions {
            let decision = Decision {
                id: id.parse()?,
                at: "2026-12-01T10:00:00+00:00".parse()?,
                said: "2026-12-01".parse()?,
                words: "Doors open.".to_owned(),
                settles: "Doors open.".to_owned(),
                task: None,
                source: "chat:1".parse()?,
                supersedes: None,
                owes_word: false,
                reach: Some(reach),
                keeps: None,
                wanted: None,
                parts: BTreeMap::new(),
                named: Vec::new(),
                word: None,
                message: None,
                question: None,
                by: None,
                asked: None,
            };
            lines += &(decision.log_line().line()? + "\n");
        }
        let decisions = self.join("decisions");
        fs::create_dir_all(&decisions)?;
        fs::write(decisions.join("events.jsonl"), lines)?;
        Ok(())
    }
}
