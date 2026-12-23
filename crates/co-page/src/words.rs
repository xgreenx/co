//! `page.words`: what the owner said on the page, who got it, and what came back.

use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Line, MemberName, Refusal, Screens, WordId};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::MailroomError;
use co_messages::messages::room::Room;
use co_messages::word::{Said, Words};
use serde::{Deserialize, Serialize};

use crate::reader::Reader;

/// `page.words`: the owner's words, the newest first.
pub struct WordsRoute;

impl WordsRoute {
    /// The most words in one answer.
    pub const MOST: usize = 50;
}

impl Route for WordsRoute {
    const NAME: &'static str = "page.words";
    type Ask = ();
    type Answer = Heard;
    const WRITES: bool = false;
}

/// The owner's words and what became of them. One whose sentence the page may not show is in `hidden` alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    /// The words.
    pub words: Vec<HeardWord>,
    /// How many more of the newest [`WordsRoute::MOST`] there are.
    pub hidden: usize,
}

/// One word of the owner's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeardWord {
    /// Its number.
    pub id: WordId,
    /// When it was written down.
    pub at: At,
    /// Its sentence.
    pub sentence: Line,
    /// Who got it as a message; empty until it goes out.
    pub readers: Vec<WordReader>,
    /// The answers to it, in the order they came.
    pub answers: Vec<WordAnswer>,
}

/// A member that got a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordReader {
    /// The member; none for one without a name.
    pub member: Option<MemberName>,
    /// Whether it asks the member for an answer; the others got a copy.
    pub asked: bool,
    /// Whether the member read it.
    pub read: bool,
}

/// A member's answer to a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordAnswer {
    /// Who answers; none for a member without a name.
    pub by: Option<MemberName>,
    /// When.
    pub at: At,
    /// What it says; none where the page may not show it.
    pub text: Option<Line>,
}

/// The `page.words` route's handler.
pub struct OwnerWords {
    /// The owner's words.
    pub words: Arc<Words>,
    /// The mailroom that holds their messages and the answers.
    pub room: Arc<Room>,
    /// The members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for OwnerWords {
    type Route = WordsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Heard, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let said = self.words.all().map_err(|error| Refusal::new(error.to_string()))?;
        let mut heard = Heard {
            words: Vec::new(),
            hidden: 0,
        };
        for said in said.iter().rev().take(WordsRoute::MOST) {
            match reader.line(&said.sentence, &[]) {
                Some(sentence) => heard.words.push(self.heard(said, sentence, &reader)?),
                None => heard.hidden += 1,
            }
        }
        Ok(heard)
    }
}

impl OwnerWords {
    fn heard(&self, said: &Said, sentence: Line, reader: &Reader) -> Result<HeardWord, Refusal> {
        let unread = |error: MailroomError| Refusal::new(format!("the messages of {} do not read: {error}", said.id));
        // The lines are found under the mailroom's lock and read off the disk without it.
        let (sent, answers) = self.room.read(|mailroom| mailroom.word_lines(said.id));
        let mut readers = Vec::new();
        for line in sent {
            let message = line.message().map_err(unread)?;
            self.room.read(|mailroom| {
                readers.extend(message.to.iter().map(|to| WordReader {
                    member: reader.member(to),
                    asked: !message.notice,
                    read: !mailroom.inbox(to).waits(message.id),
                }));
            });
        }
        let answers = answers.iter().map(|line| {
            let message = line.message().map_err(unread)?;
            Ok(WordAnswer {
                by: reader.member(&message.sender),
                at: message.at,
                text: reader.line(&message.text, &[]),
            })
        });
        Ok(HeardWord {
            id: said.id,
            at: said.at,
            sentence,
            readers,
            answers: answers.collect::<Result<_, Refusal>>()?,
        })
    }
}
