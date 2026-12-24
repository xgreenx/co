//! `page.talk`: everything said about one task: the owner's words, what came back, and the decisions that stand on them.

mod pieces;
mod place;

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Build, Clock, DecisionId, Line, MemberName, Passage, Refusal, Repo, Screens, TaskId, WordId};
use co_ledger::Day;
use co_ledger::decisions::{Decision, Ledger, Saying};
use co_messages::files::Attached;
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::MailroomError;
use co_messages::messages::record::{Sent, Until};
use co_messages::messages::room::Room;
use co_messages::word::{Said, Word, Words};
use co_store::store::Store;
use co_store::task::{TaskFile, Tasks as _};
use serde::{Deserialize, Serialize};

pub use place::{Place, PlaceError};

use crate::decisions::Places;
use crate::reader::Reader;
use pieces::{Piece, Pieces, Recorded};
use place::Number;

/// `page.talk`: what was said about a task, the newest first.
pub struct TalkRoute;

impl TalkRoute {
    /// The most entries in one answer.
    pub const MOST: usize = 50;
}

impl Route for TalkRoute {
    const NAME: &'static str = "page.talk";
    type Ask = Ask;
    type Answer = Talk;
    const WRITES: bool = false;
}

/// Which part of which talk is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The task; the general talk, of no task, without one.
    pub task: Option<TaskId>,
    /// The entry below which the answer starts; the newest without one.
    pub before: Option<Place>,
}

/// A part of a talk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// Its entries, the newest first.
    pub entries: Vec<Entry>,
    /// The `before` of the ask that goes on where this part ends; none at the first entry.
    pub next: Option<Place>,
    /// How many more entries this part has that the page may not show.
    pub hidden: usize,
}

/// One entry of a talk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its key in the order.
    pub place: Place,
    /// Its day, in UTC.
    pub day: Day,
    /// Its moment; none where only the day was written down.
    pub at: Option<At>,
    /// What was said, its kind and fields beside the ones above.
    #[serde(flatten)]
    pub what: What,
}

/// What an entry holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// A sentence or a press of the owner's on the page.
    Word {
        /// Its number.
        id: WordId,
        /// What the owner typed; the form's sentence where nothing was typed.
        text: Passage,
        /// The files that came with it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<Attached>,
        /// The task it stands in; none for one of no task.
        task: Option<TaskId>,
        /// Who got it as a message; empty until it goes out.
        readers: Vec<WordReader>,
        /// The decisions that stand on it, the first recorded first.
        settled: Vec<Settled>,
    },
    /// What the owner said elsewhere.
    Said {
        /// The owner's words.
        text: Passage,
        /// The decisions that stand on them, the first recorded first.
        settled: Vec<Settled>,
    },
    /// A member's answer to a word.
    Answer {
        /// The word.
        to: WordId,
        /// Who answers; none for a member without a name.
        by: Option<MemberName>,
        /// What it says; none where the page may not show it.
        text: Option<Passage>,
    },
}

/// A decision that stands on what the owner said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settled {
    /// Its id.
    pub id: DecisionId,
    /// The line it settles.
    pub text: Option<Line>,
    /// The decision that replaced it.
    pub replaced_by: Option<DecisionId>,
}

/// A member that got a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordReader {
    /// The member, whoever holds an ask that moved on; none for one without a name.
    pub member: Option<MemberName>,
    /// Whether it asks the member for an answer; the others got a copy.
    pub asked: bool,
    /// Whether the member read it.
    pub read: bool,
    /// What the member put its answer off for.
    pub until: Option<Line>,
}

/// The `page.talk` route's handler.
pub struct TaskTalk {
    /// The store, for the sayings and the decisions.
    pub store: Arc<Store>,
    /// The owner's words.
    pub words: Arc<Words>,
    /// The mailroom that holds their messages and the answers.
    pub room: Arc<Room>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// The company's settings, for the repositories of a project.
    pub build: Build,
    /// The clock that says which asks are still put off.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Serves for TaskTalk {
    type Route = TalkRoute;
    type Error = Refusal;

    /// A part of the talk. An entry with any text that names what the page never shows is in `hidden` alone, and a task
    /// the page never shows is refused in the words of one that does not exist.
    fn serve(&self, Ask { task, before }: Ask) -> Result<Talk, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let projects = self.build.projects()?;
        let (title, places) = self.staff.read(|index, _| {
            let known = index
                .tasks()
                .find(|known| task.as_ref().is_some_and(|task| known.id == task.as_str()));
            (known.map(|known| known.title.clone()), Places::of(index, projects))
        })?;
        let repos = task
            .as_ref()
            .and_then(|task| places.of_task(task.as_str()))
            .unwrap_or_default();
        if let Some(task) = &task {
            let shown = title.filter(|title| !reader.screen.names([task.as_str(), title], repos));
            if shown.is_none() {
                return Err(Refusal::new(format!("page.talk: no task {task}")));
            }
        }
        let sayings = match &task {
            Some(task) => Saying::all(&self.store.text(task.as_str(), TaskFile::Intake)?),
            None => Vec::new(),
        };
        let ledger = Ledger::of(&*self.store)?;
        let words = self.words.all().map_err(|error| Refusal::new(error.to_string()))?;
        let pieces = Pieces {
            task: task.as_ref(),
            sayings: &sayings,
            words: self.of_task(task.as_ref(), &words),
            history: ledger.history(),
        };
        let mut all = pieces.placed();
        self.add_answers(&mut all)?;

        let judge = Judge {
            reader: &reader,
            places: &places,
            repos,
            task: task.as_ref(),
        };
        let mut rest = all
            .into_iter()
            .rev()
            .filter(|(place, _)| before.is_none_or(|before| *place < before));
        let part: Vec<(Place, Piece<'_>)> = rest.by_ref().take(TalkRoute::MOST).collect();
        let next = rest.next().and(part.last()).map(|(place, _)| *place);
        let of = part.len();
        let mut entries = Vec::with_capacity(of);
        for (place, piece) in part {
            entries.extend(self.entry(place, &piece, &judge)?);
        }
        Ok(Talk {
            hidden: of - entries.len(),
            entries,
            next,
        })
    }
}

impl TaskTalk {
    /// The words of `all` that belong to `task`, or to no task.
    fn of_task<'w>(&self, task: Option<&TaskId>, all: &'w [Said]) -> Vec<&'w Said> {
        let mut tasks: BTreeMap<WordId, TaskId> = BTreeMap::new();
        self.room.read(|mailroom| {
            for said in all {
                let Some(word) = &said.word else { continue };
                let of = match word {
                    Word::Answer { item, .. } | Word::Later { item, .. } => mailroom.task_of_item(*item).cloned(),
                    Word::Undo { word } => tasks.get(word).cloned(),
                    named => named.task().cloned(),
                };
                tasks.extend(of.map(|of| (said.id, of)));
            }
        });
        all.iter().filter(|said| tasks.get(&said.id) == task).collect()
    }

    /// Puts each answer to a word among `pieces` beside them.
    fn add_answers<'p>(&self, pieces: &mut BTreeMap<Place, Piece<'p>>) -> Result<(), Refusal> {
        let words: Vec<&'p Said> = pieces.values().filter_map(Piece::word).collect();
        for word in words {
            // The lines are found under the mailroom's lock and read off the disk without it.
            let (_, answers) = self.room.read(|mailroom| mailroom.word_lines(word.id));
            for line in answers {
                let message = line.message().map_err(|error| TaskTalk::unread(word, &error))?;
                let place = Place::logged(message.at, Number::Message(message.id));
                pieces.entry(place).or_insert(Piece::Answer { to: word, message });
            }
        }
        Ok(())
    }

    /// The entry of `piece`; none where the page may not show it.
    fn entry(&self, place: Place, piece: &Piece<'_>, judge: &Judge<'_>) -> Result<Option<Entry>, Refusal> {
        let (at, what) = match piece {
            Piece::Word { said, recorded } => {
                let (Some(text), Some(settled)) = (judge.word(said), judge.settled(recorded)) else {
                    return Ok(None);
                };
                let what = What::Word {
                    id: said.id,
                    text,
                    files: said.files.clone(),
                    task: judge.task.cloned(),
                    readers: self.readers(said, judge)?,
                    settled,
                };
                (Some(said.at), Some(what))
            }
            Piece::Saying { saying, recorded } => (saying.said.moment(), judge.saying(saying, recorded)),
            Piece::Decided { first, recorded } => (first.said.moment(), judge.decided(first, recorded)),
            Piece::Answer { to, message } => (Some(message.at), judge.answer(to, message)),
        };
        Ok(what.map(|what| Entry {
            place,
            day: place.day(),
            at,
            what,
        }))
    }

    /// The refusal where a message of `word` or an answer to it does not read.
    fn unread(word: &Said, error: &MailroomError) -> Refusal {
        Refusal::new(format!("the messages of {} do not read: {error}", word.id))
    }

    /// Who got `word`, and how far each of them is.
    fn readers(&self, word: &Said, judge: &Judge<'_>) -> Result<Vec<WordReader>, Refusal> {
        let now = self.clock.now().into();
        // The lines are found under the mailroom's lock and read off the disk without it.
        let (sent, _) = self.room.read(|mailroom| mailroom.word_lines(word.id));
        let mut readers = Vec::new();
        for line in sent {
            let mut message = line.message().map_err(|error| TaskTalk::unread(word, &error))?;
            if !message.notice {
                let held = self.room.read(|mailroom| mailroom.line(mailroom.awaited(message.id)));
                if let Some(line) = held {
                    message = line.message().map_err(|error| TaskTalk::unread(word, &error))?;
                }
            }
            self.room.read(|mailroom| {
                readers.extend(message.to.iter().map(|to| {
                    let inbox = mailroom.inbox(to);
                    WordReader {
                        member: judge.reader.member(to),
                        asked: !message.notice,
                        read: !inbox.waits(message.id),
                        until: inbox.parked(message.id, now).and_then(|until| judge.until(until)),
                    }
                }));
            });
        }
        Ok(readers)
    }
}

/// Judges what the page may show of the entries of one talk.
struct Judge<'j> {
    reader: &'j Reader,
    places: &'j Places,
    /// The repositories of the talk's task.
    repos: &'j [Repo],
    task: Option<&'j TaskId>,
}

impl Judge<'_> {
    /// What the owner typed as `said`, or the sentence of a form without text; none where a file's name may not show
    /// either.
    fn word(&self, said: &Said) -> Option<Passage> {
        for file in &said.files {
            self.passage(&file.name.to_string(), &[], self.repos)?;
        }
        self.passage(said.typed().unwrap_or(&said.sentence), &[&said.sentence], self.repos)
    }

    fn saying(&self, saying: &Saying, recorded: &[Recorded<'_>]) -> Option<What> {
        Some(What::Said {
            // Judged with its line, whose head says where it was said and to whom.
            text: self.passage(&saying.words, &[&saying.line], self.repos)?,
            settled: self.settled(recorded)?,
        })
    }

    /// The words of `first`, on which every decision of `recorded` stands. Without one that the page may show, they
    /// would stand as words that settled nothing.
    fn decided(&self, first: &Decision, recorded: &[Recorded<'_>]) -> Option<What> {
        let settled = self.settled(recorded)?;
        if settled.is_empty() {
            return None;
        }
        Some(What::Said {
            text: self.passage(&first.words, &[], &self.places.of_decision(first)?)?,
            settled,
        })
    }

    fn answer(&self, to: &Said, message: &Sent) -> Option<What> {
        self.word(to)?;
        Some(What::Answer {
            to: to.id,
            by: self.reader.member(&message.sender),
            text: self.passage(&message.text, &[], self.repos),
        })
    }

    /// Those of `recorded` that the page may show, less each whose replacement it may not: it would stand as one that
    /// holds. None where the page may not show one of them, whose words these are.
    fn settled(&self, recorded: &[Recorded<'_>]) -> Option<Vec<Settled>> {
        let mut settled = Vec::new();
        for &(decision, by) in recorded {
            let repos = self.shown(decision)?;
            if by.is_none_or(|by| self.shown(by).is_some()) {
                settled.push(Settled {
                    id: decision.id,
                    text: self.reader.line(&decision.settles, &repos),
                    replaced_by: by.map(|by| by.id),
                });
            }
        }
        Some(settled)
    }

    /// The repositories of `decision`; none where the page may not show it, or the log of a task it names does not read.
    fn shown(&self, decision: &Decision) -> Option<Vec<Repo>> {
        let repos = self.places.of_decision(decision)?;
        let hides = self.reader.hides(decision, decision.reach.as_ref(), &repos);
        (!hides).then_some(repos)
    }

    fn until(&self, until: &Until) -> Option<Line> {
        match until {
            Until::Answer(_) => self.reader.line("an answer", &[]),
            Until::Settled(pr) => self.reader.line(&pr.to_string(), &[]),
            Until::Time(at) => self.reader.line(&at.to_string(), &[]),
        }
    }

    fn passage(&self, text: &str, beside: &[&str], repos: &[Repo]) -> Option<Passage> {
        Passage::of(text, beside, &self.reader.screen, repos).ok()
    }
}
