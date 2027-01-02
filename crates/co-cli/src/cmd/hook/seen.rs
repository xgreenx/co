//! Which parts of a review a conversation has: `co hook post` writes down each that stood whole in what a command answered it.

use std::{
    cell::OnceCell,
    collections::BTreeSet,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Seek as _,
        SeekFrom,
    },
    path::PathBuf,
};

use co_core::Home;
use co_github::Note;
use co_review::kept::{
    Given,
    Look,
    mark,
};
use co_session::{
    in_view::{
        InView,
        ToolAnswer,
    },
    session::{
        SessionId,
        Thread,
    },
    transcript::Transcript,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::cmd::hook::post::{
    Conversation,
    Kept,
};

/// The folder in the home's cache of one file per Claude conversation: the parts that it has.
pub(crate) const SEEN: &str = "co/seen";
/// The folder in the home's cache of one folder per Claude conversation: a file for each review that was printed to it.
pub(crate) const LOOKS: &str = "co/looks";
/// What the line of a transcript holds that tells of a compaction, of all or of the old results of tools alone. A text that
/// quotes it has its quotes escaped.
const COMPACTED: [&str; 2] = [
    r#""subtype":"compact_boundary""#,
    r#""subtype":"microcompact_boundary""#,
];

/// A part of a review that stood whole in a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SeenPart {
    /// The mark of its text.
    pub(crate) mark: String,
    /// How long the conversation's transcript was.
    pub(crate) length: u64,
}

impl SeenPart {
    /// How long the transcript was at the first of `parts`, each by its marks; none where one of them was never `seen`. Of a part
    /// that was printed again the last time counts.
    fn first_of(seen: &[SeenPart], parts: &[BTreeSet<String>]) -> Option<u64> {
        let last = parts.iter().map(|marks| {
            let mut same = seen.iter().rev();
            same.find(|part| marks.contains(&part.mark))
                .map(|part| part.length)
        });
        let last: Option<Vec<u64>> = last.collect();
        last?.into_iter().min()
    }

    /// Whether each of `parts`, by its marks, is one of `marks`.
    pub(crate) fn stand(marks: &BTreeSet<String>, parts: &[BTreeSet<String>]) -> bool {
        !parts.is_empty() && parts.iter().all(|part| !part.is_disjoint(marks))
    }

    /// The marks of what the kept `answers` hold of a review: its parts that stand there whole, and what people wrote on the
    /// request. None without a part.
    pub(crate) fn kept_in(answers: &[ToolAnswer]) -> BTreeSet<String> {
        let mut marks = SeenPart::marks_of(answers);
        if !marks.is_empty() {
            let headings = answers
                .iter()
                .flat_map(|answer| Note::headings(&answer.text));
            marks.extend(headings.map(mark));
        }
        marks
    }

    /// The marks of the parts of reviews that stand whole in `answers`.
    pub(crate) fn marks_of(answers: &[ToolAnswer]) -> BTreeSet<String> {
        let texts = answers.iter().map(|answer| &answer.text);
        texts.flat_map(|text| SeenPart::marks(text)).collect()
    }
}

/// Why a conversation does not hold an earlier look any more, or never held all of it.
#[derive(Debug, Error)]
pub(crate) enum Lost {
    /// Part of it went into a file or a pipe, or was not printed.
    #[error("a part of it never stood whole in this conversation")]
    Unseen,
    /// The conversation was compacted.
    #[error("this conversation was compacted since")]
    Compacted,
    /// The transcript does not tell.
    #[error("the transcript of this conversation does not read: {0}")]
    Unread(#[from] io::Error),
}

/// The parts of reviews that one conversation has.
pub(crate) struct Seen {
    /// Its file of them.
    file: PathBuf,
    /// The folder with the transcripts of all.
    projects: PathBuf,
    conversation: Conversation,
    /// Who of it, whose transcript tells of a compaction.
    thread: Thread,
    /// The marks of what its transcript shows of reviews since the last compaction, read once.
    shows: OnceCell<BTreeSet<String>>,
    /// Of a conversation that is compacted now, the marks of what it keeps: nothing else tells of it before that is over.
    stays: Option<BTreeSet<String>>,
}

impl Seen {
    pub(crate) fn of(home: &Home, conversation: &Conversation) -> Seen {
        Seen::of_thread(home, conversation, &Thread::Main)
    }

    /// What `thread` of it has. All of a conversation stand in one file, so the texts of each have to differ.
    pub(crate) fn of_thread(
        home: &Home,
        conversation: &Conversation,
        thread: &Thread,
    ) -> Seen {
        Seen {
            file: home.cache(SEEN).join(conversation.as_str()),
            projects: home.claude_projects(),
            conversation: conversation.clone(),
            thread: thread.clone(),
            shows: OnceCell::new(),
            stays: None,
        }
    }

    /// The same once it is compacted to what has the marks `stays`; as it is without them.
    pub(crate) fn compacted_to(self, stays: Option<&BTreeSet<String>>) -> Seen {
        let Some(stays) = stays else {
            return self;
        };
        Seen {
            shows: OnceCell::from(stays.clone()),
            stays: Some(stays.clone()),
            ..self
        }
    }

    /// Writes down that the conversation has `part`.
    pub(crate) fn add(&self, part: &SeenPart) -> io::Result<()> {
        Kept(&self.file).append(part)
    }

    /// Writes down that each of `texts` stands whole in the conversation from now on.
    pub(crate) fn told<'t>(
        &self,
        texts: impl Iterator<Item = &'t str>,
    ) -> io::Result<()> {
        self.marked(texts.map(mark))
    }

    /// The same of `texts` that stood there when the transcript had this `length`.
    pub(crate) fn told_at<'t>(
        &self,
        texts: impl Iterator<Item = &'t str>,
        length: u64,
    ) -> io::Result<()> {
        let mut marks = texts.map(mark);
        marks.try_for_each(|mark| self.add(&SeenPart { mark, length }))
    }

    /// The same of the texts that have these `marks`.
    pub(crate) fn marked(
        &self,
        marks: impl IntoIterator<Item = String>,
    ) -> io::Result<()> {
        let mut marks = marks.into_iter().peekable();
        if marks.peek().is_none() {
            return Ok(());
        }
        let length = self.length()?;
        marks.try_for_each(|mark| self.add(&SeenPart { mark, length }))
    }

    /// Those of `texts` that stand in the conversation still, by [`Seen::told`].
    pub(crate) fn has(&self, texts: &[String]) -> Result<BTreeSet<String>, Lost> {
        Ok(self.still(Seen::looks_of(texts))?.into_iter().collect())
    }

    /// Those of what people wrote on a request, by their `headings`, that stand there still: also where its transcript alone
    /// shows them, which is read for it.
    pub(crate) fn has_words(
        &self,
        headings: &[String],
    ) -> Result<BTreeSet<String>, Lost> {
        let has = self.in_sight(Seen::looks_of(headings))?;
        Ok(has.into_iter().collect())
    }

    /// Each of `texts` with its mark.
    fn looks_of(texts: &[String]) -> Vec<(Vec<BTreeSet<String>>, String)> {
        let looks = texts
            .iter()
            .map(|text| (vec![BTreeSet::from([mark(text)])], text.clone()));
        looks.collect()
    }

    /// What is noted of the memory `id` once the reader has it. The notes of a conversation are its subagents' too.
    pub(crate) fn memory(&self, id: &str) -> String {
        match &self.thread {
            Thread::Main => format!("memory {id}"),
            Thread::Sub(agent) => format!("memory {id} of {agent}"),
        }
    }

    /// Those of the memories `ids` that the reader has in view still; none where that does not read.
    pub(crate) fn memories(&self, ids: &[&str]) -> BTreeSet<String> {
        let looks = ids
            .iter()
            .map(|id| (vec![BTreeSet::from([mark(&self.memory(id))])], *id));
        let still = self.still(looks.collect()).unwrap_or_default();
        still.into_iter().map(str::to_owned).collect()
    }

    /// Whether the conversation has all of `look` still: each part stood whole in it, and nothing compacted it since the
    /// first of them.
    pub(crate) fn holds(&self, look: &Look) -> Result<(), Lost> {
        if let Some(stays) = &self.stays {
            return match SeenPart::stand(stays, &look.parts) {
                true => Ok(()),
                false => Err(Lost::Compacted),
            };
        }
        let first = SeenPart::first_of(&self.parts()?, &look.parts);
        if let Some(first) = first
            && !self.compacted(first)?
        {
            return Ok(());
        }
        if SeenPart::stand(self.shows(), &look.parts) {
            return Ok(());
        }
        let is_compacted = match look.given {
            _ if first.is_some() => true,
            Some(Given::Relaid) => true,
            Some(Given::At(length)) => self.compacted(length)?,
            None => false,
        };
        Err(match is_compacted {
            true => Lost::Compacted,
            false => Lost::Unseen,
        })
    }

    /// What its transcript shows behind the last compaction: what that kept, or was laid behind it, nobody writes down. Nothing
    /// where it does not read.
    fn shows(&self) -> &BTreeSet<String> {
        self.shows.get_or_init(|| {
            let view = self
                .transcript()
                .and_then(|transcript| transcript.in_view());
            let view = view.unwrap_or_else(|error| {
                tracing::debug!(%error, "what a conversation has in view does not read");
                InView::default()
            });
            SeenPart::kept_in(&view.answers)
        })
    }

    /// Those of `looks`, each with the marks of its parts, that the conversation has: [`Seen::still`], or in view by its
    /// transcript.
    pub(crate) fn in_sight<T>(
        &self,
        looks: Vec<(Vec<BTreeSet<String>>, T)>,
    ) -> Result<Vec<T>, Lost> {
        let numbered = looks.iter().enumerate();
        let numbered = numbered.map(|(nth, (parts, _))| (parts.clone(), nth));
        let still: BTreeSet<usize> =
            self.still(numbered.collect())?.into_iter().collect();
        let looks = looks.into_iter().enumerate();
        let has = looks.filter(|(nth, (parts, _))| {
            still.contains(nth) || SeenPart::stand(self.shows(), parts)
        });
        Ok(has.map(|(_, (_, look))| look).collect())
    }

    /// Those of `looks`, each with the marks of its parts, that the conversation has still.
    pub(crate) fn still<T>(
        &self,
        looks: Vec<(Vec<BTreeSet<String>>, T)>,
    ) -> Result<Vec<T>, Lost> {
        if let Some(stays) = &self.stays {
            let kept = looks.into_iter();
            let kept = kept.filter(|(parts, _)| SeenPart::stand(stays, parts));
            return Ok(kept.map(|(_, look)| look).collect());
        }
        let seen = self.parts()?;
        let looks = looks
            .into_iter()
            .filter_map(|(parts, look)| Some((SeenPart::first_of(&seen, &parts)?, look)));
        let mut looks: Vec<(u64, T)> = looks.collect();
        // Nothing is behind a compaction that a later one is not: the first length without one behind it parts them.
        let mut firsts: Vec<u64> = looks.iter().map(|(first, _)| *first).collect();
        firsts.sort_unstable();
        firsts.dedup();
        let (mut from, mut to) = (0, firsts.len());
        while from < to {
            let middle = (from + to) / 2;
            let first = firsts.get(middle).copied().unwrap_or(u64::MAX);
            match self.compacted(first)? {
                true => from = middle + 1,
                false => to = middle,
            }
        }
        let since = firsts.get(from).copied().unwrap_or(u64::MAX);
        looks.retain(|(first, _)| *first >= since);
        Ok(looks.into_iter().map(|(_, look)| look).collect())
    }

    /// What stood whole in it.
    fn parts(&self) -> io::Result<Vec<SeenPart>> {
        let text = match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            read => read?,
        };
        let parts = text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok());
        Ok(parts.collect())
    }

    /// How long its transcript is now.
    pub(crate) fn length(&self) -> io::Result<u64> {
        Ok(fs::metadata(self.transcript()?.path())?.len())
    }

    /// Its transcript.
    fn transcript(&self) -> io::Result<Transcript> {
        let id: SessionId = self
            .conversation
            .as_str()
            .parse()
            .map_err(io::Error::other)?;
        let transcript = Transcript::of_session(&self.projects, &id)?
            .and_then(|transcript| transcript.of_thread(&self.thread));
        Ok(transcript.ok_or(io::ErrorKind::NotFound)?)
    }

    /// Whether its transcript tells of a compaction behind its first `length` bytes. One that is shorter now is another one. It is
    /// looked for each time: it lies in another chat once the conversation went there.
    fn compacted(&self, length: u64) -> io::Result<bool> {
        let mut file = File::open(self.transcript()?.path())?;
        if file.metadata()?.len() < length {
            return Ok(true);
        }
        file.seek(SeekFrom::Start(length))?;
        let mut lines = BufReader::new(file).split(b'\n');
        lines.try_fold(false, |found, line| {
            let line = line?;
            let line = String::from_utf8_lossy(&line);
            Ok(found || COMPACTED.iter().any(|mark| line.contains(mark)))
        })
    }
}
