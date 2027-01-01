//! The finder of the company's daemon: for each step it starts `co memory fit` with the texts that the member may read, and of what
//! that names it hands over the store's own words.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Clock,
    Command,
    Refusal,
};
use co_memory::{
    LooksToml,
    described::{
        Text,
        TextKind,
    },
    finder::{
        Finder,
        Found,
        Kind,
        Memory,
        NoLook,
        Purse,
        Step,
        fit::{
            Bears,
            Fitting,
            Look,
            Quoted as _,
            Readable,
        },
    },
};
use co_store::stamp::UtcDay as _;
use jiff::Timestamp;

use super::described::Nearby;

/// The finder behind `[looks]` of `memory.toml`.
pub struct Fits<C> {
    /// The texts and their descriptions.
    pub nearby: Arc<Nearby>,
    /// This program.
    pub program: PathBuf,
    /// What the looks of the day cost.
    pub purse: Purse,
    /// The time.
    pub clock: C,
}

impl<C> Fits<C> {
    /// The texts that `member` may read at `now` and that are for it, the oldest first, so that the parts that models read stay the
    /// same from look to look.
    fn texts(&self, member: &str, now: Timestamp) -> Result<Vec<Text>, Refusal> {
        let memories = &self.nearby.memories;
        let rights = memories.rights(&[member.to_owned()])?;
        let mut texts = memories.texts(now)?;
        texts.retain(|text| rights.may_read(text) && rights.is_for(text));
        texts.sort_by_key(|text| (text.task.is_some(), text.from.map(Timestamp::from)));
        Ok(texts)
    }
}

/// What is shown of a text.
trait Shown {
    fn line(&self, words: &str) -> Option<&str>;
    fn memory(&self, words: &str) -> Memory;
}

impl Shown for Text {
    /// The line of it in which the copied `words` stand. Of a decision it is one of the owner's own words or of what they settle:
    /// the question that he was asked is none of his. None where it stands elsewhere.
    fn line(&self, words: &str) -> Option<&str> {
        self.says.as_ref().unwrap_or(&self.words).line_of(words)
    }

    /// What the member reads of it: for whom it holds and what ends it, the line that bears on its step, and all of it.
    fn memory(&self, words: &str) -> Memory {
        let line = self.line(words);
        let line = line.map_or_else(String::new, |line| format!("> {line}\n"));
        Memory {
            id: self.id.clone(),
            kind: match self.kind {
                TextKind::Decision => Kind::Decision,
                TextKind::Note => Kind::Note,
                TextKind::Rule => Kind::Rule,
            },
            text: format!(
                "(holds for {}; {})\n{line}{}",
                self.reach, self.until, self.words
            ),
        }
    }
}

impl<C: Clock + Send + Sync> Finder for Fits<C> {
    fn command(&self, step: &Step, ends: Timestamp) -> Result<Command<'static>, NoLook> {
        let now = self.clock.now();
        let looks = LooksToml::of(&self.nearby.memories.build).map_err(Refusal::of)?;
        let ways = looks.ways();
        if ways.is_empty() {
            return Err(NoLook::Off);
        }
        let member = step.who.member.as_str();
        let described = self.nearby.descriptions()?;
        let texts = self.texts(member, now)?.into_iter().map(|text| {
            let known = described.of(&text).cloned();
            let (when, gist) = known.map(|known| (known.when, known.gist)).unzip();
            Readable {
                text,
                when: when.unwrap_or_default(),
                gist: gist.unwrap_or_default(),
            }
        });
        let roster = self.nearby.memories.store.roster().map_err(Refusal::of)?;
        let role = roster.by_session(member).map(|member| member.role.clone());
        let look = Look {
            about: step.about.clone(),
            state: step.state(role),
            texts: texts.collect(),
            ways,
            writer: looks.writer().map(str::to_owned),
            folder: self.nearby.state.clone(),
            ends,
        };
        let most = look.most();
        let look = serde_json::to_vec(&look).map_err(Refusal::of)?;
        let taken = self.purse.takes(now.utc_day(), most, looks.dollars_a_day());
        match taken.map_err(Refusal::of)? {
            false => Err(NoLook::Spent),
            true => {
                let program = self.program.display().to_string();
                let argv = [program, "memory".to_owned(), "fit".to_owned()];
                Ok(Command::new(argv, Duration::MAX).input(look))
            }
        }
    }

    fn found(&self, step: &Step, printed: &[u8]) -> Result<Found, Refusal> {
        let now = self.clock.now();
        let Fitting {
            bears,
            most,
            report,
        } = serde_json::from_slice(printed).map_err(Refusal::of)?;
        // What began before midnight was taken from the day before.
        if step.at.utc_day() == now.utc_day() {
            let left = (most - report.dollars()).max(0.0);
            let returned = self.purse.returns(now.utc_day(), left);
            if let Err(error) = returned {
                tracing::warn!(%error, "co memory: a look counts as more than it cost");
            }
        }
        let texts = match bears.is_empty() {
            true => Vec::new(),
            false => self.texts(step.who.member.as_str(), now)?,
        };
        let mut memories = Vec::new();
        for Bears { id, key, words } in &bears {
            let text = texts.iter().find(|text| text.id == *id);
            // Another wording is another text, which nobody held against the step.
            let Some(text) = text.filter(|text| text.key() == *key) else {
                continue;
            };
            memories.push(text.memory(words));
        }
        Ok(Found {
            memories,
            dollars: Some(report.dollars()),
            report,
        })
    }
}
