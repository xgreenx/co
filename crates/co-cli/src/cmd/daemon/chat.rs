//! What a person typed into a member's conversations, and the one message of it that some words stand in.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    path::Path,
};

use co_core::{
    At,
    OneLine as _,
    Refusal,
};
use co_ledger::decisions::{
    EntryId,
    Message,
    Said,
};
use co_session::{
    conversation::Conversations,
    prompt::Prompted,
    transcript::Transcript,
    typed::Typed,
};
use jiff::{
    SignedDuration,
    Timestamp,
    tz::TimeZone,
};

/// How far a message may lie from the time that its copy was written down with.
const APART: SignedDuration = SignedDuration::from_mins(5);

/// How many characters words have at least that are looked for within a longer message: shorter ones stand in many.
const TELLING: usize = 16;

/// A member's conversations, the one it is in and those it left for an empty one.
pub struct Chat {
    conversations: Vec<Conversations>,
    /// What a person typed into them, oldest first, each prompt once.
    typed: Vec<(Timestamp, Prompted)>,
}

impl Chat {
    /// Reads what a person typed into `conversations`. `co` is the path of the `co` command a summons names.
    pub fn read(conversations: Vec<Conversations>, co: &str) -> Result<Chat, Refusal> {
        let mut typed: HashMap<String, (Timestamp, Prompted)> = HashMap::new();
        for conversation in &conversations {
            let read = Typed::past(conversation.transcripts(), &HashMap::new(), co);
            for prompt in read.map_err(|error| Chat::unread(&error))?.prompts {
                let at = Timestamp::try_from(prompt.at)
                    .map_err(|error| Chat::unread(&error))?;
                typed.entry(prompt.uuid.clone()).or_insert((at, prompt));
            }
        }
        let mut typed: Vec<(Timestamp, Prompted)> = typed.into_values().collect();
        typed.sort_by(|one, other| (one.0, &one.1.uuid).cmp(&(other.0, &other.1.uuid)));
        Ok(Chat {
            conversations,
            typed,
        })
    }

    /// The one message that `named` names: by its entry's id, or by some of its words. Refused where none or several hold
    /// them, the several with their times and ids.
    pub fn message(&self, named: &str) -> Result<Message, Refusal> {
        let none = || {
            Refusal::new(format!(
                "no message that a person typed into your conversation holds {named:?}: copy a few words of it as they stand there"
            ))
        };
        let fits = |typed: &&(Timestamp, Prompted)| {
            typed.1.uuid == named || typed.1.quotes(named)
        };
        let found: Vec<&(Timestamp, Prompted)> = self.typed.iter().filter(fits).collect();
        match found.as_slice() {
            [] => Err(none()),
            [one] => self
                .messages(&[*one])?
                .into_values()
                .next()
                .ok_or_else(none),
            several => {
                let lines = several
                    .iter()
                    .map(|(at, prompt)| format!("\n- {} {}", At::from(*at), prompt.uuid));
                Err(Refusal::new(format!(
                    "{} messages hold {named:?}: give more of its words, or its id{}",
                    several.len(),
                    lines.collect::<String>()
                )))
            }
        }
    }

    /// For each of `copies`, when words were said and the words: the one message that they were copied from. That is one of the
    /// same time, or of the same day where only the day is known, which holds them; short ones have to be all of it. None
    /// where no message or more than one fits.
    pub fn of_copies(
        &self,
        copies: &[(Said, &str)],
    ) -> Result<Vec<Option<Message>>, Refusal> {
        let found = copies.iter().map(|(said, words)| {
            let is_then = |at: Timestamp| match said.moment() {
                Some(moment) => at.duration_since(moment.into()).abs() <= APART,
                None => at.to_zoned(TimeZone::UTC).date() == said.day().date(),
            };
            let is_telling = words.one_line().chars().count() >= TELLING;
            let mut fits = self.typed.iter().filter(|(at, prompt)| {
                is_then(*at)
                    && match is_telling {
                        true => prompt.quotes(words),
                        false => prompt.is_all(words),
                    }
            });
            fits.next().filter(|_| fits.next().is_none())
        });
        let found: Vec<Option<&(Timestamp, Prompted)>> = found.collect();
        let wanted: Vec<&(Timestamp, Prompted)> =
            found.iter().copied().flatten().collect();
        let messages = self.messages(&wanted)?;
        let of = |typed: &(Timestamp, Prompted)| messages.get(&typed.1.uuid).cloned();
        Ok(found.into_iter().map(|typed| typed.and_then(of)).collect())
    }

    /// The messages of `ids` by their ids, without those that the conversations hold no more.
    pub fn named(
        &self,
        ids: &HashSet<String>,
    ) -> Result<HashMap<String, Message>, Refusal> {
        let named = self.typed.iter().filter(|(_, one)| ids.contains(&one.uuid));
        self.messages(&named.collect::<Vec<_>>())
    }

    /// What `message` says in its conversation under `projects` now; none where that is gone or holds it no more.
    pub fn says_now(
        projects: &Path,
        message: &Message,
    ) -> Result<Option<String>, Refusal> {
        let session = message.session.parse().map_err(Refusal::of)?;
        let transcript = Transcript::of_session(projects, &session);
        let Some(transcript) = transcript.map_err(|error| Chat::unread(&error))? else {
            return Ok(None);
        };
        let at = Timestamp::from(message.at);
        let turns = transcript.turns(at, at + SignedDuration::from_millis(1));
        let turns = turns.map_err(|error| Chat::unread(&error))?;
        let id = message.id.to_string();
        let now = turns.into_iter().find(|turn| turn.entry == id);
        Ok(now.map(|now| now.text.trim().to_owned()))
    }

    /// The messages of `wanted` with their text as it was written, by their entries' ids: each transcript is read once.
    fn messages(
        &self,
        wanted: &[&(Timestamp, Prompted)],
    ) -> Result<HashMap<String, Message>, Refusal> {
        let times = || wanted.iter().map(|(at, _)| *at);
        let (Some(first), Some(last)) = (times().min(), times().max()) else {
            return Ok(HashMap::new());
        };
        let past = last + SignedDuration::from_millis(1);
        let ids: HashSet<&str> = wanted.iter().map(|(_, prompt)| &*prompt.uuid).collect();
        let mut messages: HashMap<String, Message> = HashMap::new();
        let transcripts = self
            .conversations
            .iter()
            .flat_map(Conversations::transcripts);
        for transcript in transcripts {
            let session = Chat::session(transcript)?;
            let turns = transcript
                .turns(first, past)
                .map_err(|error| Chat::unread(&error))?;
            for turn in turns {
                if !ids.contains(&*turn.entry) {
                    continue;
                }
                let id: EntryId = turn.entry.parse().map_err(Refusal::of)?;
                messages.entry(turn.entry).or_insert(Message {
                    id,
                    session: session.clone(),
                    at: At::exact(turn.at),
                    text: turn.text.trim().to_owned(),
                    kept: Vec::new(),
                });
            }
        }
        Ok(messages)
    }

    /// The uuid that names `transcript`.
    fn session(transcript: &Transcript) -> Result<String, Refusal> {
        let name = transcript.path().file_stem();
        let name =
            name.ok_or_else(|| Refusal::new("a conversation's file has no name"))?;
        Ok(name.to_string_lossy().into_owned())
    }

    fn unread(error: &dyn std::fmt::Display) -> Refusal {
        Refusal::new(format!("your conversation does not read: {error}"))
    }
}
