//! Which parts of a review a conversation has: `co hook post` writes down each that stood whole in what a command answered it.

use std::{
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
use co_review::kept::Look;
use co_session::{
    session::SessionId,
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
}

impl Seen {
    pub(crate) fn of(home: &Home, conversation: &Conversation) -> Seen {
        Seen {
            file: home.cache(SEEN).join(conversation.as_str()),
            projects: home.claude_projects(),
            conversation: conversation.clone(),
        }
    }

    /// Writes down that the conversation has `part`.
    pub(crate) fn add(&self, part: &SeenPart) -> io::Result<()> {
        Kept(&self.file).append(part)
    }

    /// Whether the conversation has all of `look` still: each part stood whole in it, and nothing compacted it since the
    /// first of them.
    pub(crate) fn holds(&self, look: &Look) -> Result<(), Lost> {
        let text = match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            read => read?,
        };
        let seen: Vec<SeenPart> = text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        // Of a part that was printed again the last time counts.
        let last = look.parts.iter().map(|marks| {
            let mut same = seen.iter().rev();
            same.find(|part| marks.contains(&part.mark))
        });
        let last: Option<Vec<&SeenPart>> = last.collect();
        let first = last.ok_or(Lost::Unseen)?.into_iter();
        let first = first.min_by_key(|part| part.length).ok_or(Lost::Unseen)?;
        match self.compacted(first.length)? {
            true => Err(Lost::Compacted),
            false => Ok(()),
        }
    }

    /// Whether its transcript tells of a compaction behind its first `length` bytes. One that is shorter now is another one. It is
    /// looked for each time: it lies in another chat once the conversation went there.
    fn compacted(&self, length: u64) -> io::Result<bool> {
        let id: SessionId = self
            .conversation
            .as_str()
            .parse()
            .map_err(io::Error::other)?;
        let transcript = Transcript::of_session(&self.projects, &id)?;
        let transcript = transcript.ok_or(io::ErrorKind::NotFound)?;
        let mut file = File::open(transcript.path())?;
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
