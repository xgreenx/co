//! What a person typed into a member's conversations, and the one message of it that some words stand in.

use std::collections::HashMap;

use co_core::{
    At,
    Refusal,
};
use co_ledger::{
    Day,
    decisions::{
        EntryId,
        Message,
    },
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

    /// For each of `asked`, the day that words were said on and the words: the one message of that day that holds them; none
    /// where no message or more than one does.
    pub fn of_days(
        &self,
        asked: &[(Day, &str)],
    ) -> Result<Vec<Option<Message>>, Refusal> {
        let found: Vec<Option<&(Timestamp, Prompted)>> = asked
            .iter()
            .map(|(day, words)| {
                let mut fits = self.typed.iter().filter(|(at, prompt)| {
                    at.to_zoned(TimeZone::UTC).date() == day.date()
                        && prompt.quotes(words)
                });
                fits.next().filter(|_| fits.next().is_none())
            })
            .collect();
        let wanted: Vec<&(Timestamp, Prompted)> =
            found.iter().copied().flatten().collect();
        let messages = self.messages(&wanted)?;
        let of = |typed: &(Timestamp, Prompted)| messages.get(&typed.1.uuid).cloned();
        Ok(found.into_iter().map(|typed| typed.and_then(of)).collect())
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
                if !wanted.iter().any(|(_, prompt)| prompt.uuid == turn.entry) {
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
