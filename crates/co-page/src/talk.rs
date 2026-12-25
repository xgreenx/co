//! `page.talk`: everything said about one task: the owner's words, what came back, the decisions that stand on them, the
//! members' notes, the questions that wait on the owner, and what merged each day.

pub(crate) mod pieces;

use std::collections::BTreeMap;
use std::mem;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{
    At, Build, Clock, DecisionId, MemberName, Presence, PullRequestRef, Refusal, Repo, StaffRoute, StaffRow, TaskId,
    Told, WordId,
};
use co_ledger::decisions::{Decision, Ledger, RowName, Saying};
use co_ledger::{Day, Projects};
use co_messages::files::Attached;
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::MailroomError;
use co_messages::messages::record::{Awaited, Sent, Until};
use co_messages::messages::room::Room;
use co_messages::question::About;
use co_messages::word::{Said, Word, Words};
use co_shown::{Line, Passage, Screens};
use co_store::store::ReadStore;
use co_store::task::{TaskFile, Tasks as _};
use serde::{Deserialize, Serialize};

use crate::decisions::Places;
use crate::place::{Number, Place};
use crate::plans::{Planned, Plans};
use crate::reader::Reader;
use pieces::{Logged, Piece, Pieces, Recorded};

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
    /// The row of the task's plan whose entries alone are asked for; the whole talk without one.
    pub row: Option<RowName>,
    /// The entry below which the answer starts; the newest without one.
    pub before: Option<Place>,
}

/// A part of a talk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The row of the task's plan it is about; none for one of the whole task.
    pub row: Option<Line>,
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
        /// How far it is; none once it is answered, and for one that asks nobody.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stands: Option<Stands>,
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
        /// The files that go with it; none beside a text that is not shown.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<Attached>,
    },
    /// What a member that works on the task told the owner by itself.
    Note {
        /// Who wrote it; none for a member without a name.
        by: Option<MemberName>,
        /// What it says; none where the page may not show it.
        text: Option<Passage>,
        /// The files it carries.
        files: Vec<Attached>,
    },
    /// A question of the task that waits on the owner. It leaves the talk once it ends.
    Question {
        /// Its number on the owner's list.
        n: u32,
        /// Who asks; none for a member without a name.
        by: Option<MemberName>,
        /// The question; none where the page may not show it.
        text: Option<Line>,
    },
    /// What merged on one day. It stands at the first merge of the day, so a day is unread once.
    Merged {
        /// The pull requests, in the order merged.
        prs: Vec<PullRequestRef>,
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

/// How far a word is that waits for its answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Stands {
    /// It has gone to nobody yet.
    Unsent {
        /// When it was said.
        since: At,
    },
    /// Nobody it waits for has read it.
    Sent {
        /// The member it waits for; none for one without a name.
        to: Option<MemberName>,
        /// Since when it waits there.
        since: At,
    },
    /// A member has it.
    Taken {
        /// The member; none for one without a name.
        by: Option<MemberName>,
        /// The member's role; none where the page may not show it.
        role: Option<Line>,
        /// When the member read it; none for one the member put aside without an answer.
        since: Option<At>,
    },
    /// The member that has it is still in the turn in which it read it.
    Writing {
        /// The member; none for one without a name.
        by: Option<MemberName>,
        /// The member's role; none where the page may not show it.
        role: Option<Line>,
        /// When the member read it.
        since: At,
    },
}

impl Stands {
    /// Its place on the way to an answer: of several members the furthest one counts.
    fn step(&self) -> u8 {
        match self {
            Stands::Unsent { .. } => 0,
            Stands::Sent { .. } => 1,
            Stands::Taken { .. } => 2,
            Stands::Writing { .. } => 3,
        }
    }
}

/// The `page.talk` route's handler, over the handler of the staff list.
pub struct TaskTalk<S> {
    /// The store, for the sayings and the decisions.
    pub store: Arc<ReadStore>,
    /// The owner's words.
    pub words: Arc<Words>,
    /// The mailroom that holds their messages and the answers.
    pub room: Arc<Room>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// Where the staff list comes from, which says who is at work.
    pub at_work: S,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// The company's settings, for the repositories of a project.
    pub build: Build,
    /// The clock that says which asks are still put off.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl<S: Serves<Route = StaffRoute>> Serves for TaskTalk<S> {
    type Route = TalkRoute;
    type Error = Refusal;

    /// A part of the talk. An entry with any text that names what the page never shows is in `hidden` alone, and a task
    /// the page never shows is refused in the words of one that does not exist. A row the page never shows has an empty
    /// talk, as one that nobody spoke of.
    fn serve(&self, Ask { task, row, before }: Ask) -> Result<Talk, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let projects = Projects::of(&self.build)?;
        let (known, places) = self.staff.read(|index, _| {
            let known = task.as_ref().and_then(|task| index.task(task));
            (known.map(Logged::of), Places::of(index, projects))
        })?;
        let repos = task
            .as_ref()
            .and_then(|task| places.of_task(task.as_str()))
            .unwrap_or_default();
        if let Some(task) = &task {
            let title = known.as_ref().map(|known| known.title.as_str());
            reader.may_show(TalkRoute::NAME, task, title, repos)?;
        }
        let plans = Plans::of(&self.store, task.iter().cloned());
        let plan = task.as_ref().and_then(|task| plans.get(task));
        let of = match (&task, &row) {
            (Some(task), Some(row)) => {
                let plan = plan.ok_or_else(|| Refusal::new(format!("page.talk: the plan of {task} cannot be read")))?;
                if reader.hides_row(row, task, plan, repos) {
                    return Ok(Talk::default());
                }
                Some((task, row))
            }
            (None, Some(row)) => return Err(Refusal::new(format!("page.talk: {row} is a row of no task"))),
            (_, None) => None,
        };
        let sayings = match &task {
            Some(task) => Saying::all(&self.store.text(task.as_str(), TaskFile::Intake)?),
            None => Vec::new(),
        };
        let ledger = Ledger::of(&*self.store)?;
        let words = self.words.all()?;
        let pieces = Pieces {
            task: task.as_ref(),
            sayings: &sayings,
            words: self.of_task(task.as_ref(), &words),
            history: ledger.history(),
        };
        let concerns = |piece: &Piece<'_>| of.is_none_or(|(task, row)| piece.concerns(task, row));
        let mut all = pieces.placed();
        all.retain(|_, piece| concerns(piece));
        self.add_answers(&mut all)?;
        if let Some(task) = &task {
            all.extend(self.questions(task).into_iter().filter(|(_, piece)| concerns(piece)));
        }
        if let Some(mut known) = known {
            let notes = mem::take(&mut known.notes);
            all.extend(notes.into_iter().filter(|(_, piece)| concerns(piece)));
            let mut merges = reader.shown_merges(mem::take(&mut known.merges), repos);
            if let Some((_, row)) = of {
                merges = known.of_row(&merges, row);
            }
            all.extend(Piece::by_day(merges));
        }

        let list = self.at_work.serve(()).map_err(Refusal::of)?;
        let judge = Judge {
            reader: &reader,
            staff: &list.staff,
            places: &places,
            repos,
            task: task.as_ref(),
            plan,
        };
        let part = Place::part(all, before.as_ref(), TalkRoute::MOST, |place, piece| {
            self.entry(place.clone(), &piece, &judge)
        })?;
        Ok(Talk {
            entries: part.entries,
            next: part.next,
            hidden: part.hidden,
        })
    }
}

impl<S> TaskTalk<S> {
    /// The words of `all` that belong to `task`, each with the row it is about, or to no task.
    pub(crate) fn of_task<'w>(&self, task: Option<&TaskId>, all: &'w [Said]) -> Vec<(&'w Said, Option<RowName>)> {
        let mut tasks: BTreeMap<WordId, About> = BTreeMap::new();
        self.room.read(|mailroom| {
            for said in all {
                let Some(word) = &said.word else { continue };
                let of = match word {
                    Word::Answer { item, .. } | Word::AskBack { item, .. } | Word::Later { item, .. } => {
                        mailroom.task_of_item(*item).map(|task| About {
                            task: task.clone(),
                            row: mailroom.row_of_item(*item).cloned(),
                        })
                    }
                    Word::Undo { word } => tasks.get(word).cloned(),
                    Word::About { task, row, .. } => Some(About {
                        task: task.clone(),
                        row: row.clone(),
                    }),
                    named => named.task().cloned().map(|task| About { task, row: None }),
                };
                tasks.extend(of.map(|of| (said.id, of)));
            }
        });
        let own = all.iter().filter_map(|said| match (tasks.remove(&said.id), task) {
            (Some(about), Some(task)) if about.task == *task => Some((said, about.row)),
            (None, None) => Some((said, None)),
            _ => None,
        });
        own.collect()
    }

    /// Puts each answer to a word among `pieces` beside them.
    pub(crate) fn add_answers<'p>(&self, pieces: &mut BTreeMap<Place, Piece<'p>>) -> Result<(), Refusal> {
        let words: Vec<_> = pieces
            .values()
            .filter_map(|piece| Some((piece.word()?, piece.row())))
            .collect();
        for (word, row) in words {
            // The lines are found under the mailroom's lock and read off the disk without it.
            let (_, answers) = self.room.read(|mailroom| mailroom.word_lines(word.id));
            for line in answers {
                let message = Box::new(line.message().map_err(|error| Self::unread(word, &error))?);
                let place = Place::logged(message.at, Number::Message(message.id));
                let row = row.clone();
                pieces.entry(place).or_insert(Piece::Answer { to: word, row, message });
            }
        }
        Ok(())
    }

    /// The questions of `task` to the owner that are open.
    pub(crate) fn questions<'p>(&self, task: &TaskId) -> Vec<(Place, Piece<'p>)> {
        self.room.read(|mailroom| {
            let open = mailroom.questions().open();
            let asked = open
                .filter(|open| open.question.about.task == *task)
                .filter_map(|open| {
                    let item = mailroom.awaited_item(open.item?)?;
                    let place = Place::logged(open.since, Number::Item(item.n));
                    let (item, row) = (Box::new(item.clone()), open.question.about.row.clone());
                    Some((place, Piece::Question { item, row }))
                });
            asked.collect()
        })
    }

    /// The entry of `piece`; none where the page may not show it, or the row it is about.
    fn entry(&self, place: Place, piece: &Piece<'_>, judge: &Judge<'_>) -> Result<Option<Entry>, Refusal> {
        let row = match piece.row().map(|row| judge.row(&row)) {
            Some(None) => return Ok(None),
            row => row.flatten(),
        };
        let (at, what) = match piece {
            Piece::Word { said, recorded, .. } => {
                let (Some(text), Some(settled)) = (judge.word(said), judge.settled(recorded)) else {
                    return Ok(None);
                };
                let (readers, stands) = self.readers(said, judge)?;
                let what = What::Word {
                    id: said.id,
                    text,
                    files: said.files.clone(),
                    task: judge.task.cloned(),
                    readers,
                    stands,
                    settled,
                };
                (Some(said.at), Some(what))
            }
            Piece::Saying { saying, recorded } => (saying.said.moment(), judge.saying(saying, recorded)),
            Piece::Decided { first, recorded } => (first.said.moment(), judge.decided(first, recorded)),
            Piece::Answer { message, .. } => (Some(message.at), judge.mail(piece)),
            Piece::Note { .. } | Piece::Question { .. } | Piece::Merged(_) => (Some(place.at()), judge.mail(piece)),
        };
        Ok(what.map(|what| Entry {
            day: place.day(),
            place,
            at,
            row,
            what,
        }))
    }

    /// The refusal where a message of `word` or an answer to it does not read.
    fn unread(word: &Said, error: &MailroomError) -> Refusal {
        Refusal::new(format!("the messages of {} do not read: {error}", word.id))
    }

    /// Who got `word` and how far each of them is, and how far the word itself.
    fn readers(&self, word: &Said, judge: &Judge<'_>) -> Result<(Vec<WordReader>, Option<Stands>), Refusal> {
        let now = self.clock.now().into();
        // The lines are found under the mailroom's lock and read off the disk without it.
        let (sent, answers) = self.room.read(|mailroom| mailroom.word_lines(word.id));
        let mut readers = Vec::new();
        let mut stands = sent.is_empty().then_some(Stands::Unsent { since: word.at });
        for line in sent {
            let mut message = line.message().map_err(|error| Self::unread(word, &error))?;
            if !message.notice {
                let held = self.room.read(|mailroom| mailroom.line(mailroom.awaited(message.id)));
                if let Some(line) = held {
                    message = line.message().map_err(|error| Self::unread(word, &error))?;
                }
            }
            self.room.read(|mailroom| {
                for to in &message.to {
                    let inbox = mailroom.inbox(to);
                    let reader = WordReader {
                        member: judge.reader.member(to),
                        asked: !message.notice,
                        read: !inbox.waits(message.id),
                        until: inbox.parked(message.id, now).and_then(|until| judge.until(until)),
                    };
                    if reader.asked {
                        let stand = judge.stands(&reader, to, message.at, inbox.read_at(message.id));
                        if stands.as_ref().is_none_or(|further| further.step() < stand.step()) {
                            stands = Some(stand);
                        }
                    }
                    readers.push(reader);
                }
            });
        }
        Ok((readers, stands.filter(|_| answers.is_empty())))
    }
}

/// Judges what the page may show of the entries of one talk.
pub(crate) struct Judge<'j> {
    pub(crate) reader: &'j Reader,
    /// The members and what each does now.
    pub(crate) staff: &'j [StaffRow],
    pub(crate) places: &'j Places,
    /// The repositories of the talk's task.
    pub(crate) repos: &'j [Repo],
    pub(crate) task: Option<&'j TaskId>,
    /// The task's plan; none for the general talk, and where it was not read.
    pub(crate) plan: Option<&'j Planned>,
}

impl Judge<'_> {
    fn row(&self, row: &RowName) -> Option<Line> {
        self.reader.row_line(row, self.task?, self.plan, self.repos)
    }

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

    /// `piece` where it is one the owner reads as mail; none for their own words, and where the page may not show it.
    pub(crate) fn mail(&self, piece: &Piece<'_>) -> Option<What> {
        match piece {
            Piece::Answer { to, message, .. } => self.answer(to, message),
            Piece::Note { by, told } => Some(self.note(by, told)),
            Piece::Question { item, .. } => self.question(item),
            Piece::Merged(prs) => Some(What::Merged {
                prs: prs.iter().map(|(_, pr)| pr.clone()).collect(),
            }),
            Piece::Word { .. } | Piece::Saying { .. } | Piece::Decided { .. } => None,
        }
    }

    fn note(&self, by: &str, told: &Told) -> What {
        let text = self.passage(&told.text, &[], self.repos);
        What::Note {
            by: self.reader.member(by),
            files: self.files(text.as_ref(), &told.files),
            text,
        }
    }

    /// Those of `files` whose names the page may show; none beside a text that is not shown.
    fn files(&self, text: Option<&Passage>, files: &[Attached]) -> Vec<Attached> {
        let shown = |file: &&Attached| self.passage(&file.name.to_string(), &[], self.repos).is_some();
        let files = files.iter().filter(|_| text.is_some());
        files.filter(shown).cloned().collect()
    }

    fn question(&self, item: &Awaited) -> Option<What> {
        let mut repos = self.repos.to_vec();
        self.reader.item(item, &[], &mut repos).ok()?;
        Some(What::Question {
            n: item.n,
            by: self.reader.member(&item.by),
            text: self.reader.line(&item.what, &repos),
        })
    }

    fn answer(&self, to: &Said, message: &Sent) -> Option<What> {
        self.word(to)?;
        let text = self.passage(&message.text, &[], self.repos);
        Some(What::Answer {
            to: to.id,
            by: self.reader.member(&message.sender),
            files: self.files(text.as_ref(), &message.files),
            text,
        })
    }

    /// Those of `recorded` that the page may show, less each whose replacement it may not: it would stand as one that
    /// holds. None where the page may not show one of them, whose words these are.
    fn settled(&self, recorded: &[Recorded<'_>]) -> Option<Vec<Settled>> {
        let mut settled = Vec::new();
        for &(decision, by) in recorded {
            let repos = self.reader.repos_of(decision, self.places)?;
            if by.is_none_or(|by| self.reader.repos_of(by, self.places).is_some()) {
                settled.push(Settled {
                    id: decision.id,
                    text: self.reader.line(&decision.settles, &repos),
                    replaced_by: by.map(|by| by.id),
                });
            }
        }
        Some(settled)
    }

    /// How far a word is with `reader`, the member with session `session`, which it reached at `came` and who read it at
    /// `read`.
    fn stands(&self, reader: &WordReader, session: &str, came: At, read: Option<At>) -> Stands {
        let by = reader.member.clone();
        if !reader.read {
            return Stands::Sent { to: by, since: came };
        }
        let row = self.staff.iter().find(|row| row.session == session);
        let role = row.and_then(|row| self.reader.line(&row.role, &[]));
        let turn = row
            .filter(|row| row.state == Presence::Working)
            .and_then(|row| row.since);
        match read {
            Some(since) if turn.is_some_and(|began| began <= since) => Stands::Writing { by, role, since },
            since => Stands::Taken { by, role, since },
        }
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
