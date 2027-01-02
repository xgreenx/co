//! The finder of the company's daemon: for each step it starts `co memory fit` with the texts that the member may read, and of what
//! that names it hands over the store's own words, and above them the judge's sentence where that keeps to them.

use std::{
    borrow::Cow,
    collections::BTreeSet,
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
        Waiting,
        fit::{
            Bears,
            Fitting,
            Look,
            Quoted as _,
            Readable,
            Sentence,
            Weighed,
        },
    },
};
use co_store::stamp::UtcDay as _;
use co_usage::Jobs;
use jiff::Timestamp;

use super::described::Nearby;
use crate::cmd::hook::seen::Seen;

/// The finder behind `[looks]` of `memory.toml`.
pub struct Fits<C> {
    /// The texts and their descriptions.
    pub nearby: Arc<Nearby>,
    /// This program.
    pub program: PathBuf,
    /// What the looks of the day cost.
    pub purse: Purse,
    /// What each member's jobs spent, the questions of its looks among them.
    pub jobs: Jobs,
    /// What the judge weighed lately.
    pub weighed: Weighed,
    /// The time.
    pub clock: C,
}

impl<C> Fits<C> {
    /// The decisions and notes that `looks` search for `member`, which it may read at `now` and which are for it, the oldest first, so
    /// that the parts that models read stay the same from look to look. The company's own texts and skills are for `co memory near`.
    fn texts(
        &self,
        looks: &LooksToml,
        member: &str,
        now: Timestamp,
    ) -> Result<Vec<Text>, Refusal> {
        let memories = &self.nearby.memories;
        let rights = memories.rights(&[member.to_owned()])?;
        let mut texts = match looks.clean() {
            true => memories.standing_notes(now)?,
            false => memories.texts(now)?,
        };
        texts.retain(|text| {
            text.shown_as().is_some() && rights.may_read(text) && rights.is_for(text)
        });
        texts.sort_by_key(|text| (text.task.is_some(), text.from.map(Timestamp::from)));
        Ok(texts)
    }

    /// The ids of those of `texts` that were weighed for the reader of `step` just now.
    fn rests(&self, step: &Step, texts: &[Text]) -> BTreeSet<String> {
        let rest = self.weighed.still(step);
        let rest = texts.iter().filter(|text| {
            let key = rest.get(&text.id);
            key.is_some_and(|key| *key == text.key())
        });
        rest.map(|text| text.id.clone()).collect()
    }

    /// The ids of those of `texts` that the reader of `step` has in view or is about to get at `now`.
    fn without(&self, step: &Step, texts: &[Text], now: Timestamp) -> BTreeSet<String> {
        let mut without = BTreeSet::new();
        let waiting = Waiting::of(&self.nearby.memories.home, &step.conversation);
        match waiting.coming(&step.thread, now) {
            Ok(coming) => without.extend(coming),
            Err(error) => {
                tracing::warn!(%error, "co memory: what waits for a reader does not read, so it may be judged again");
            }
        }
        if let Ok(conversation) = step.conversation.to_string().parse() {
            let seen =
                Seen::of_thread(&self.nearby.memories.home, &conversation, &step.thread);
            let ids: Vec<&str> = texts.iter().map(|text| text.id.as_str()).collect();
            without.extend(seen.memories(&ids));
        }
        without
    }
}

/// What is shown of a text.
trait Shown {
    fn shown_as(&self) -> Option<Kind>;
    fn line(&self, words: &str) -> Option<&str>;
    fn shows(&self, kind: Kind) -> String;
    fn sentence(&self, bears: &Bears) -> Option<Sentence>;
    fn memory(&self, bears: &Bears) -> Option<Memory>;
}

impl Shown for Text {
    /// What it is to its reader; none for a part of the company's own texts or a skill, which no look shows.
    fn shown_as(&self) -> Option<Kind> {
        match self.kind {
            TextKind::Decision => Some(Kind::Decision),
            TextKind::Note => Some(Kind::Note),
            TextKind::Rule => None,
        }
    }

    /// The line of it in which the copied `words` stand. Of a decision it is one of the owner's own words or of what they settle:
    /// the question that he was asked is none of his. None where it stands elsewhere.
    fn line(&self, words: &str) -> Option<&str> {
        match &self.says {
            Some(says) => says
                .words
                .line_of(words)
                .or_else(|| says.settles.line_of(words)),
            None => self.words.line_of(words),
        }
    }

    /// The command that prints all of it. A file stands there by its whole path: where the member works, another one may have its name.
    fn shows(&self, kind: Kind) -> String {
        let id = &self.id;
        match (&self.file, kind) {
            (Some(file), _) => {
                let file = file.display().to_string();
                let quoted = shlex::try_quote(&file).map(Cow::into_owned);
                format!("cat {}", quoted.unwrap_or(file))
            }
            (None, Kind::Decision) => format!("co decision show {id}"),
            (None, Kind::Note) => format!("co recall {id}"),
        }
    }

    /// What becomes of the judge's sentence. Of a decision it is held against what [`Shown::line`] looks through: the question that the
    /// owner was asked decides nothing.
    fn sentence(&self, bears: &Bears) -> Option<Sentence> {
        let sentence = match &self.says {
            Some(says) => bears.sentence(&[&says.words, &says.settles]),
            None => bears.sentence(&[&self.words]),
        }?;
        Some(match self.line(&bears.words) {
            Some(_) => sentence,
            None => Sentence::Unproved,
        })
    }

    /// What the member reads of it: the judge's sentence, the line that bears on its step, for whom it holds and what ends it, and all
    /// of it. None of what no look shows.
    fn memory(&self, bears: &Bears) -> Option<Memory> {
        let kind = self.shown_as()?;
        let is_said = self.sentence(bears) == Some(Sentence::Said);
        let line = self.line(&bears.words);
        let line = line.map_or_else(String::new, |line| format!("> {line}\n"));
        Some(Memory {
            id: self.id.clone(),
            kind,
            text: format!(
                "{line}(holds for {}; {})\n{}",
                self.reach, self.until, self.words
            ),
            says: is_said.then(|| bears.say.trim().to_owned()),
            shows: self.shows(kind),
        })
    }
}

impl<C: Clock + Send + Sync> Finder for Fits<C> {
    /// A table that does not read counts as on, so that each look tells of it.
    fn is_on(&self) -> bool {
        let looks = LooksToml::of(&self.nearby.memories.build);
        looks.map_or(true, |looks| !looks.ways().is_empty())
    }

    fn came(&self, step: &Step) {
        self.weighed.came(step);
    }

    fn command(&self, step: &Step, ends: Timestamp) -> Result<Command<'static>, NoLook> {
        let now = self.clock.now();
        let looks = LooksToml::of(&self.nearby.memories.build).map_err(Refusal::of)?;
        let ways = looks.ways();
        if ways.is_empty() {
            return Err(NoLook::Off);
        }
        let member = step.who.member.as_str();
        let described = self.nearby.descriptions()?;
        let texts = self.texts(&looks, member, now)?;
        if texts.is_empty() {
            return Err(NoLook::Empty);
        }
        let without = self.without(step, &texts, now);
        let rests = self.rests(step, &texts);
        let texts = texts.into_iter().map(|text| {
            let known = described.of(&text).cloned();
            let holds = known.as_ref().map(|known| known.holds);
            let (when, gist) = known.map(|known| (known.when, known.gist)).unzip();
            Readable {
                text,
                when: when.unwrap_or_default(),
                gist: gist.unwrap_or_default(),
                holds,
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
            without,
            rests,
            folder: self.nearby.state.clone(),
            jobs: self.jobs.log(member),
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
            weighed,
            most,
            mut report,
        } = serde_json::from_slice(printed).map_err(Refusal::of)?;
        self.weighed.add(step, weighed);
        // What began before midnight was taken from the day before.
        if step.at.utc_day() == now.utc_day() {
            let left = most - report.dollars();
            let returned = self.purse.returns(now.utc_day(), left);
            if let Err(error) = returned {
                tracing::warn!(%error, "co memory: a look counts as more than it cost");
            }
        }
        let texts = match bears.is_empty() {
            true => Vec::new(),
            false => {
                let looks = LooksToml::of(&self.nearby.memories.build);
                let looks = looks.map_err(Refusal::of)?;
                self.texts(&looks, step.who.member.as_str(), now)?
            }
        };
        let mut memories = Vec::new();
        report.sentences.clear();
        for one in &bears {
            let text = texts.iter().find(|text| text.id == one.id);
            // Another wording is another text, which nobody held against the step.
            let Some(text) = text.filter(|text| text.key() == one.key) else {
                continue;
            };
            let Some(memory) = text.memory(one) else {
                continue;
            };
            let sentence = text.sentence(one);
            report
                .sentences
                .extend(sentence.map(|sentence| (text.id.clone(), sentence)));
            memories.push(memory);
        }
        Ok(Found {
            memories,
            dollars: Some(report.dollars()),
            report,
        })
    }
}
