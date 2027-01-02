//! `page.talk`: everything said about one task: the owner's words, what came back, the decisions that stand on them, the
//! members' notes, the questions that wait on the owner, and what merged each day.

mod older;
pub(crate) mod pieces;

use std::{
    cell::OnceCell,
    collections::BTreeMap,
    fmt,
    ops::{
        Bound,
        Not,
    },
    str::FromStr,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    Clock,
    DecisionId,
    DifferenceId,
    Late,
    MemberName,
    Presence,
    PullRequestRef,
    Refusal,
    Repo,
    StaffRoute,
    StaffRow,
    TaskId,
    TimePart,
    Told,
    WordId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::{
    Day,
    Projects,
    decisions::{
        Decision,
        EntryId,
        KeptLedger,
        Ledger,
        Message,
        Moment,
        Place as SentencePlace,
        RowName,
        Saying,
    },
};
use co_messages::{
    files::Attached,
    members::KeptStaff,
    messages::{
        mailroom::MailroomError,
        record::{
            Awaited,
            Sent,
            Until,
        },
        room::Room,
    },
    question::About,
    word::{
        CommentReader,
        NoPiece,
        Said,
        Word,
        Words,
    },
};
use co_shown::{
    Line,
    Passage,
    Screens,
};
use co_store::{
    action::Action,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        RowEnd,
        TaskFile,
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    decisions::Places,
    place::{
        Number,
        PartOf,
        Place,
    },
    reader::Reader,
};
use older::Olders;
use pieces::{
    Logged,
    OwnWord,
    Piece,
    Pieces,
    Recorded,
};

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

/// A part of a talk, and who reads what the owner writes there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// The part.
    #[serde(flatten)]
    pub part: PartOf<Entry>,
    /// Whom a comment written there now asks; none in the general talk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes_to: Option<Reads>,
}

/// Whom a comment asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Reads {
    /// Whoever works on a piece, now or once somebody takes it.
    Piece {
        /// The piece's key; none where the page may not show its name.
        key: Option<Line>,
        /// Who has it; none while nobody does, and for a member without a name.
        by: Option<MemberName>,
        /// Whether their chat is on it now. One whose chat is on something else is called back.
        works: bool,
    },
    /// The team lead of the task, or the managers.
    Member {
        /// The lead; none where the managers answer.
        lead: Option<MemberName>,
        /// Why no piece is asked.
        why: Why,
    },
}

/// Why a comment asks nobody at a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It is about a whole task.
    Epic,
    /// No plan holds the piece.
    NoPiece,
    /// The piece is over.
    Over,
    /// The task is closed.
    Closed,
    /// Whoever has the piece works in another vendor's program, which takes no row.
    OtherProgram,
}

impl From<NoPiece> for Why {
    fn from(why: NoPiece) -> Why {
        match why {
            NoPiece::Epic => Why::Epic,
            NoPiece::Unplanned => Why::NoPiece,
            NoPiece::Over => Why::Over,
            NoPiece::Closed => Why::Closed,
            NoPiece::OtherProgram => Why::OtherProgram,
        }
    }
}

/// Which part of which talk is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The task; the general talk, of no task, without one.
    pub task: Option<TaskId>,
    /// The row of the task's plan whose entries alone are asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowName>,
    /// The entry below which the answer starts; the newest without one.
    pub before: Option<Place>,
    /// The saying of the owner's that the answer is to hold in its middle, as a link names it. Refused beside `before` and
    /// where the talk has none of that id; where the page may not show it, it counts in `hidden` and is not among the entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<SaidId>,
}

/// What a link to one saying of the owner's names it by, `#task/<task>/said/<id>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SaidId {
    /// A sentence or a press on the page.
    Word(WordId),
    /// A message of a chat.
    Message(EntryId),
}

/// A text that is no id of a saying.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no id of a saying: W-0001 or 0f8fad5b-d9cb-469f-a165-70867728950e")]
pub struct SaidIdError(String);

impl FromStr for SaidId {
    type Err = SaidIdError;

    fn from_str(text: &str) -> Result<SaidId, SaidIdError> {
        let word = text.parse().map(SaidId::Word);
        let message = |_| text.parse().map(SaidId::Message);
        word.or_else(message)
            .map_err(|_| SaidIdError(text.to_owned()))
    }
}

impl fmt::Display for SaidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaidId::Word(id) => id.fmt(f),
            SaidId::Message(id) => id.fmt(f),
        }
    }
}

co_core::as_text!(SaidId);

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
        /// The row of the task's plan that it is about, by itself or by the question or the word that it is about; none where
        /// the page may not show the row's name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
        /// The browser it was written in, as the owner named it; none where the page may not show that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<Line>,
        /// Who got it as a message; empty until it goes out.
        readers: Vec<WordReader>,
        /// Whether the owner can hand it to the team lead now: it waits at a piece of work where nobody has read it, and the lead
        /// does not have that piece.
        #[serde(default, skip_serializing_if = "Not::not")]
        to_lead: bool,
        /// How far it is; none once it is answered, and for one that asks nobody.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stands: Option<Stands>,
        /// The decisions that stand on it, the first recorded first.
        settled: Vec<Settled>,
    },
    /// What the owner said elsewhere.
    Said {
        /// The message they are, whole; none where no message is known that holds them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<EntryId>,
        /// The owner's words.
        text: Passage,
        /// The decisions that stand on them, the first recorded first.
        settled: Vec<Settled>,
    },
    /// A member's answer to a word.
    Answer {
        /// The word.
        to: WordId,
        /// The row of the task's plan that the word is about; none where the page may not show the row's name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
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
        /// The row of the task's plan that it is about; none where the page may not show the row's name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
        /// The row whose time ran out that it answers for, and the part of that time; none where the page may not show
        /// the row's name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        late: Option<LateRow>,
    },
    /// A question of the task that waits on the owner. It leaves the talk once it ends.
    Question {
        /// Its number on the owner's list.
        n: u32,
        /// Who asks; none for a member without a name.
        by: Option<MemberName>,
        /// The question; none where the page may not show it.
        text: Option<Line>,
        /// The row of the task's plan that it is about; none where the page may not show the row's name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<RowName>,
    },
    /// What merged on one day, in the talk at a row what merged for it. It stands at the last merge of the day.
    Merged {
        /// The pull requests, in the order merged.
        prs: Vec<PullRequestRef>,
    },
    /// The end of a row of the task's plan. It leaves the talk where the row is open again.
    Ended {
        /// The row.
        row: RowName,
        /// How it ended.
        end: End,
        /// The rows that it was split into, those whose names the page may show.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        into: Vec<RowName>,
        /// Its pull requests that merged, in the order they were named for it.
        prs: Vec<PullRequestRef>,
    },
}

/// How a row of a plan ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Its work is done.
    Done,
    /// It was given up or cancelled.
    Dropped,
    /// Its work goes on in other rows.
    Split,
}

/// The row whose time ran out that a note answers for, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LateRow {
    /// The row's short name.
    pub row: Line,
    /// The part of its time that the note is about.
    pub part: TimePart,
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
    /// The sentences of the owner's that get no work of their own, for the page to fold: each that the line holds, and each that
    /// asks for nothing. Those that the page may not show are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_work: Vec<WithoutWork>,
    /// What is done otherwise than it says, or gets no work, by older words of the owner's, for the owner to look at. Those that the
    /// page may not show are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_older: Vec<ByOlder>,
}

/// An older decision that is said to settle a difference, in the place of a question to the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByOlder {
    /// The difference.
    pub id: DifferenceId,
    /// The owner's newer words that it is from.
    pub newer: Line,
    /// What comes instead.
    pub instead: Line,
    /// The older decision.
    pub decision: DecisionId,
    /// The owner's words there.
    pub words: Line,
    /// What we had asked before those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Line>,
    /// Why they fit, as whoever gave the difference says.
    pub fits: Line,
    /// Who said as the second person whether they do; none while nobody did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Line>,
    /// Why that one doubts it, so that the owner is asked; none too where the page may not show why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doubt: Option<Line>,
    /// How it stands now, whatever of the texts the page may show; none where nothing rests on it, or a plan does not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stands: Option<OlderStands>,
}

/// How a difference stands that an older decision is said to settle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OlderStands {
    /// Nobody said as the second person yet whether the older decision settles it.
    Unconfirmed,
    /// The older decision settles it.
    Settled,
    /// The older decision does not settle it, or no more, and the owner is not asked.
    Unsettled,
    /// The owner is asked and has not answered.
    Waits,
    /// The owner agreed to it.
    Agreed,
    /// The owner answered and gave no plain yes.
    Refused,
}

/// A sentence of the owner's that gets no work of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithoutWork {
    /// The sentence.
    pub text: Line,
    /// Why it gets none.
    pub why: NoWork,
}

/// Why a sentence gets no work of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoWork {
    /// The decision's line holds it.
    Settled,
    /// It asks for nothing.
    NoWish,
}

/// A member that got a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordReader {
    /// The member, whoever holds an ask that moved on; none for one without a name, and at a piece that nobody has.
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
        /// The member it waits for; none for one without a name, and at a piece that nobody has.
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
    /// The store, for the sayings.
    pub store: Arc<ReadStore>,
    /// The decisions.
    pub ledger: Arc<KeptLedger>,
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
    /// the page never shows is refused in the words of one that does not exist.
    fn serve(&self, ask: Ask) -> Result<Talk, Refusal> {
        let Ask {
            task,
            row,
            before,
            said,
        } = ask;
        if before.is_some() && said.is_some() {
            return Err(Refusal::new(
                "a part starts below an entry or holds a saying, not both",
            ));
        }
        if task.is_none() && row.is_some() {
            return Err(Refusal::new("a row is asked for with its task"));
        }
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let projects = Projects::of(&self.build)?;
        let (known, places, tasks) = self.staff.read(|index, _| {
            let known = task.as_ref().and_then(|task| index.task(task));
            let places = Places::of(index, projects);
            (known.map(Logged::of), places, index.shared())
        })?;
        let repos = task
            .as_ref()
            .and_then(|task| places.of_task(task.as_str()))
            .unwrap_or_default();
        if let Some(task) = &task {
            let title = known.as_ref().map(|known| known.title.as_str());
            reader.may_show(TalkRoute::NAME, task, title, repos)?;
        }
        let sayings = match &task {
            Some(task) => Saying::all(&self.store.text(task.as_str(), TaskFile::Intake)?),
            None => Vec::new(),
        };
        let ledger = self.ledger.read()?.ledger;
        let words = self.words.all()?;
        let pieces = Pieces {
            task: task.as_ref(),
            sayings: &sayings,
            words: self.of_task(task.as_ref(), &words),
            ledger: &ledger,
        };
        let mut all = pieces.placed();
        self.add_answers(&mut all)?;
        if let Some((task, mut known)) = task.as_ref().zip(known) {
            known
                .merges
                .retain(|merge| reader.names_pr(&merge.pr, repos));
            self.add_logged(&mut all, task, known.entries);
            if let Some(row) = &row {
                all.retain(|_, piece| piece.row() == Some(row));
            }
            all.extend(Piece::by_day(&known.merges, row.as_ref()));
        }

        let before = match &said {
            Some(said) => Self::around(said, &all, &ledger)?,
            None => before,
        };
        let list = self.at_work.serve(()).map_err(Refusal::of)?;
        let judge = Judge {
            reader: &reader,
            staff: &list.staff,
            places: &places,
            repos,
            task: task.as_ref(),
        };
        let olders = Olders {
            ledger: &ledger,
            states: self.room.read(|mailroom| {
                let questions = mailroom.questions();
                let asked = questions.on_differences();
                asked.map(|(id, _)| (id, questions.stands(id))).collect()
            }),
            projects: places.projects(),
            store: &self.store,
            moment: Moment::at(&*self.store, self.store.now().utc_day()),
            tasks,
            plans: OnceCell::new(),
        };
        let goes = task
            .as_ref()
            .map(|task| self.words.goes_to(task, row.as_ref()));
        // Every row of a task has its one lead.
        let lead = goes.as_ref().and_then(CommentReader::lead);
        let lead = lead.map(str::to_owned);
        let goes_to = goes.map(|goes| self.reads(goes, &judge));
        let part = Place::part(all, before.as_ref(), TalkRoute::MOST, |place, piece| {
            self.entry(place.clone(), &piece, lead.as_deref(), (&judge, &olders))
        })?;
        Ok(Talk { part, goes_to })
    }
}

impl<S> TaskTalk<S> {
    /// The place below which a part starts that holds `said` in its middle; none where the newest entries hold it.
    fn around(
        said: &SaidId,
        all: &BTreeMap<Place, Piece<'_>>,
        ledger: &Ledger,
    ) -> Result<Option<Place>, Refusal> {
        let (place, _) = all
            .iter()
            .find(|(_, piece)| piece.is(said, ledger))
            .ok_or_else(|| {
                Refusal::new(format!("nothing in this talk has the id {said}"))
            })?;
        let newer = (Bound::Excluded(place), Bound::Unbounded);
        let mut newer = all.range::<Place, _>(newer);
        Ok(newer
            .nth(TalkRoute::MOST / 2)
            .map(|(place, _)| place.clone()))
    }

    /// The words of `all` that belong to `task`, or to no task, each with its row.
    pub(crate) fn of_task<'w>(
        &self,
        task: Option<&TaskId>,
        all: &'w [Said],
    ) -> Vec<OwnWord<'w>> {
        let mut places: BTreeMap<WordId, About> = BTreeMap::new();
        self.room.read(|mailroom| {
            for said in all {
                let Some(word) = &said.word else { continue };
                let of = match word {
                    Word::Answer { item, .. }
                    | Word::AskBack { item, .. }
                    | Word::Later { item, .. } => mailroom.place_of_item(*item),
                    other => match other.names() {
                        Some(word) => places.get(&word).cloned(),
                        None => other.task().map(|task| About {
                            task: task.clone(),
                            row: other.row().cloned(),
                        }),
                    },
                };
                places.extend(of.map(|of| (said.id, of)));
            }
        });
        let own = all.iter().filter_map(|said| {
            let about = places.remove(&said.id);
            let of = about.as_ref().map(|about| &about.task);
            (of == task).then(|| OwnWord {
                said,
                row: about.and_then(|about| about.row),
            })
        });
        own.collect()
    }

    /// Puts each answer to a word among `pieces` beside them.
    pub(crate) fn add_answers<'p>(
        &self,
        pieces: &mut BTreeMap<Place, Piece<'p>>,
    ) -> Result<(), Refusal> {
        let words = pieces.values().filter_map(|piece| match piece {
            Piece::Word { word, .. } => Some(word.clone()),
            _ => None,
        });
        let words: Vec<OwnWord<'p>> = words.collect();
        for to in words {
            // The lines are found under the mailroom's lock and read off the disk without it.
            let (_, answers) = self.room.read(|mailroom| mailroom.word_lines(to.said.id));
            for line in answers {
                let message = line.message();
                let message =
                    Box::new(message.map_err(|error| Self::unread(to.said, &error))?);
                let place = Place::logged(message.at, Number::Message(message.id));
                let to = to.clone();
                pieces.entry(place).or_insert(Piece::Answer { to, message });
            }
        }
        Ok(())
    }

    /// Puts the open questions of `task` and the `entries` of its log among `pieces`.
    pub(crate) fn add_logged<'p>(
        &self,
        pieces: &mut BTreeMap<Place, Piece<'p>>,
        task: &TaskId,
        entries: Vec<(Place, Piece<'p>)>,
    ) {
        pieces.extend(self.questions(task));
        pieces.extend(entries);
    }

    /// The questions of `task` to the owner that are open.
    fn questions<'p>(&self, task: &TaskId) -> Vec<(Place, Piece<'p>)> {
        self.room.read(|mailroom| {
            let open = mailroom.questions().open();
            let asked = open
                .filter(|open| open.question.about.task == *task)
                .filter_map(|open| {
                    let item = mailroom.awaited_item(open.item?)?;
                    let place = Place::logged(open.since, Number::Item(item.n));
                    let piece = Piece::Question {
                        item: Box::new(item.clone()),
                        row: open.question.about.row.clone(),
                    };
                    Some((place, piece))
                });
            asked.collect()
        })
    }

    /// The entry of `piece`, in a task that `lead` leads; none where the page may not show it.
    fn entry(
        &self,
        place: Place,
        piece: &Piece<'_>,
        lead: Option<&str>,
        (judge, olders): (&Judge<'_>, &Olders<'_>),
    ) -> Result<Option<Entry>, Refusal> {
        let (at, what) = match piece {
            Piece::Word {
                word: OwnWord { said, row },
                recorded,
            } => {
                let (Some(text), Some(settled)) =
                    (judge.word(said), judge.settled(recorded, olders))
                else {
                    return Ok(None);
                };
                let (readers, stands) = self.readers(said, judge)?;
                let what = What::Word {
                    id: said.id,
                    text,
                    files: said.files.clone(),
                    task: judge.task.cloned(),
                    row: judge.row(row.as_ref()),
                    browser: judge.reader.line(&said.browser, &[]),
                    readers,
                    to_lead: self
                        .room
                        .read(|mailroom| mailroom.handed(said.id, lead).is_ok()),
                    stands,
                    settled,
                };
                (Some(said.at), Some(what))
            }
            Piece::Saying { saying, recorded } => {
                (saying.said.moment(), judge.saying(saying, recorded, olders))
            }
            Piece::Message { message, recorded } => {
                (Some(message.at), judge.message(message, recorded, olders))
            }
            Piece::Decided { first, recorded } => {
                (first.said.moment(), judge.decided(first, recorded, olders))
            }
            Piece::Answer { message, .. } => (Some(message.at), judge.mail(piece)),
            Piece::Note { .. }
            | Piece::Question { .. }
            | Piece::Merged(_)
            | Piece::Ended { .. } => (Some(place.at()), judge.mail(piece)),
        };
        Ok(what.map(|what| Entry {
            day: place.day(),
            place,
            at,
            what,
        }))
    }

    /// Who reads a comment that `goes` there, as the page names them.
    fn reads(&self, goes: CommentReader, judge: &Judge<'_>) -> Reads {
        match goes {
            CommentReader::Piece { action, .. } => {
                let (by, works) = self.room.read(|mailroom| {
                    let by = mailroom.worker_of(&action);
                    (
                        by.and_then(|by| judge.reader.member(by)),
                        mailroom.runner(&action).is_some(),
                    )
                });
                let key = judge.reader.line(&action.to_string(), judge.repos);
                Reads::Piece { key, by, works }
            }
            CommentReader::Member { lead, why } => Reads::Member {
                lead: lead.and_then(|lead| judge.reader.member(&lead)),
                why: why.into(),
            },
        }
    }

    /// The refusal where a message of `word` or an answer to it does not read.
    fn unread(word: &Said, error: &MailroomError) -> Refusal {
        Refusal::new(format!("the messages of {} do not read: {error}", word.id))
    }

    /// Who got `word` and how far each of them is, and how far the word itself.
    fn readers(
        &self,
        word: &Said,
        judge: &Judge<'_>,
    ) -> Result<(Vec<WordReader>, Option<Stands>), Refusal> {
        // The lines are found under the mailroom's lock and read off the disk without it.
        let (sent, answers) = self.room.read(|mailroom| mailroom.word_lines(word.id));
        let mut readers = Vec::new();
        let mut stands = sent.is_empty().then_some(Stands::Unsent { since: word.at });
        for line in sent {
            let mut message =
                line.message().map_err(|error| Self::unread(word, &error))?;
            // An ask that moved stands where it lies now, by the message that it moved from.
            if message.reply.is_some() {
                continue;
            }
            if !message.notice {
                let held = self
                    .room
                    .read(|mailroom| mailroom.line(mailroom.awaited(message.id)));
                if let Some(line) = held {
                    message =
                        line.message().map_err(|error| Self::unread(word, &error))?;
                }
            }
            let action = message.action();
            self.room.read(|mailroom| {
                for to in &message.to {
                    // At a piece whoever works on it reads it.
                    let inbox = mailroom.inbox(&Action::place_of(to));
                    let session = match &action {
                        Some(action) => mailroom.worker_of(action).unwrap_or_default(),
                        None => to,
                    };
                    let reader = WordReader {
                        member: judge.reader.member(session),
                        asked: !message.notice,
                        read: !inbox.waits(message.id),
                        until: inbox
                            .parked(message.id)
                            .and_then(|until| judge.until(until)),
                    };
                    if reader.asked {
                        let stand = judge.stands(
                            &reader,
                            session,
                            message.at,
                            inbox.read_at(message.id),
                        );
                        if stands
                            .as_ref()
                            .is_none_or(|further| further.step() < stand.step())
                        {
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
}

impl Judge<'_> {
    /// What the owner typed as `said`, or the sentence of a form without text; none where a file's name may not show
    /// either.
    pub(crate) fn word(&self, said: &Said) -> Option<Passage> {
        for file in &said.files {
            self.passage(&file.name.to_string(), &[], self.repos)?;
        }
        self.passage(
            said.typed().unwrap_or(&said.sentence),
            &[&said.sentence],
            self.repos,
        )
    }

    fn saying(
        &self,
        saying: &Saying,
        recorded: &[Recorded<'_>],
        olders: &Olders<'_>,
    ) -> Option<What> {
        Some(What::Said {
            message: None,
            // Judged with its line, whose head says where it was said and to whom.
            text: self.passage(&saying.words, &[&saying.line], self.repos)?,
            settled: self.settled(recorded, olders)?,
        })
    }

    /// `message` whole: the owner reads all that they said.
    fn message(
        &self,
        message: &Message,
        recorded: &[Recorded<'_>],
        olders: &Olders<'_>,
    ) -> Option<What> {
        let settled = self.settled(recorded, olders)?;
        if settled.is_empty() {
            return None;
        }
        Some(What::Said {
            message: Some(message.id.clone()),
            text: self.passage(&message.text, &[], self.repos)?,
            settled,
        })
    }

    /// The words of `first`, on which every decision of `recorded` stands. Without one that the page may show, they
    /// would stand as words that settled nothing.
    fn decided(
        &self,
        first: &Decision,
        recorded: &[Recorded<'_>],
        olders: &Olders<'_>,
    ) -> Option<What> {
        let settled = self.settled(recorded, olders)?;
        if settled.is_empty() {
            return None;
        }
        Some(What::Said {
            message: None,
            text: self.passage(&first.words, &[], &self.places.of_decision(first)?)?,
            settled,
        })
    }

    /// `piece` where it is one the owner reads as mail; none for their own words, and where the page may not show it.
    pub(crate) fn mail(&self, piece: &Piece<'_>) -> Option<What> {
        match piece {
            Piece::Answer { to, message } => self.answer(to, message),
            Piece::Note { by, told, row } => Some(self.note(by, told, row.as_ref())),
            Piece::Question { item, row } => self.question(item, row.as_ref()),
            Piece::Merged(merges) => Some(What::Merged {
                prs: merges.iter().map(|merge| merge.pr.clone()).collect(),
            }),
            Piece::Ended {
                row,
                end,
                into,
                prs,
            } => {
                let prs = prs.iter().filter(|pr| self.reader.names_pr(pr, self.repos));
                Some(What::Ended {
                    row: self.row(Some(row))?,
                    end: match end {
                        RowEnd::Done => End::Done,
                        RowEnd::GivenUp if into.is_empty() => End::Dropped,
                        RowEnd::GivenUp => End::Split,
                    },
                    into: into
                        .iter()
                        .filter_map(|part| self.row(Some(part)))
                        .collect(),
                    prs: prs.cloned().collect(),
                })
            }
            Piece::Word { .. }
            | Piece::Saying { .. }
            | Piece::Message { .. }
            | Piece::Decided { .. } => None,
        }
    }

    /// `row`, where the page may show its name.
    pub(crate) fn row(&self, row: Option<&RowName>) -> Option<RowName> {
        self.reader.row_name(row?, self.repos)
    }

    fn note(&self, by: &str, told: &Told, row: Option<&RowName>) -> What {
        let text = self.passage(&told.text, &[], self.repos);
        What::Note {
            by: self.reader.member(by),
            files: self.files(text.as_ref(), &told.files),
            text,
            row: self.row(row),
            late: told.late.as_ref().and_then(|late| self.late(late)),
        }
    }

    /// `late` as the page shows it; none where the row's name may not be shown.
    fn late(&self, late: &Late) -> Option<LateRow> {
        Some(LateRow {
            row: self.reader.line(&late.row, self.repos)?,
            part: late.part,
        })
    }

    /// Those of `files` whose names the page may show; none beside a text that is not shown.
    fn files(&self, text: Option<&Passage>, files: &[Attached]) -> Vec<Attached> {
        let shown = |file: &&Attached| {
            self.passage(&file.name.to_string(), &[], self.repos)
                .is_some()
        };
        let files = files.iter().filter(|_| text.is_some());
        files.filter(shown).cloned().collect()
    }

    fn question(&self, item: &Awaited, row: Option<&RowName>) -> Option<What> {
        let mut repos = self.repos.to_vec();
        self.reader.item(item, &[], &mut repos).ok()?;
        Some(What::Question {
            n: item.n,
            by: self.reader.member(&item.by),
            text: self.reader.line(&item.what, &repos),
            row: self.row(row),
        })
    }

    fn answer(&self, to: &OwnWord<'_>, message: &Sent) -> Option<What> {
        self.word(to.said)?;
        let text = self.passage(&message.text, &[], self.repos);
        Some(What::Answer {
            to: to.said.id,
            row: self.row(to.row.as_ref()),
            by: self.reader.member(&message.sender),
            files: self.files(text.as_ref(), &message.files),
            text,
        })
    }

    /// Those of `recorded` that the page may show, less each whose replacement it may not: it would stand as one that
    /// holds. None where the page may not show one of them, whose words these are.
    fn settled(
        &self,
        recorded: &[Recorded<'_>],
        olders: &Olders<'_>,
    ) -> Option<Vec<Settled>> {
        let mut settled = Vec::new();
        for &(decision, by) in recorded {
            let repos = self.reader.repos_of(decision, self.places)?;
            if by.is_none_or(|by| self.reader.repos_of(by, self.places).is_some()) {
                settled.push(Settled {
                    id: decision.id,
                    text: self.reader.line(&decision.settles, &repos),
                    replaced_by: by.map(|by| by.id),
                    without_work: self
                        .without_work(olders.ledger.placed(decision.id), &repos),
                    by_older: self.by_older(decision.id, olders, &repos),
                });
            }
        }
        Some(settled)
    }

    /// The differences from `order`, a decision in `repos`, that an older decision is said to settle.
    fn by_older(
        &self,
        order: DecisionId,
        olders: &Olders<'_>,
        repos: &[Repo],
    ) -> Vec<ByOlder> {
        let ledger = olders.ledger;
        let given = ledger.differences(order);
        let shown = given
            .filter(|one| !ledger.is_replaced(one))
            .filter_map(|one| {
                let before = one.by.as_ref()?;
                let older = ledger.recorded(before.decision)?;
                let of_older = self.reader.repos_of(older, self.places)?;
                let line = |text: &str| self.reader.line(text, repos);
                let older_line = |text: &str| self.reader.line(text, &of_older);
                let fits = ledger.fits_of(one.id);
                // Without the question the words would read as if none had been asked.
                let question = match &older.question {
                    Some(asked) => Some(self.reader.asked(asked, &of_older)?),
                    None => None,
                };
                Some(ByOlder {
                    id: one.id,
                    newer: line(ledger.words_behind(one)?)?,
                    instead: line(&one.instead.proposed)?,
                    decision: before.decision,
                    words: older_line(&before.words)?,
                    question,
                    fits: line(&before.fits)?,
                    by: fits.and_then(|fits| line(&fits.by)),
                    doubt: fits.and_then(|fits| line(fits.doubt.as_ref()?)),
                    stands: olders.stands(one),
                })
            });
        shown.collect()
    }

    /// Those of `placed`, sentences of a decision in `repos`, that get no work.
    fn without_work(
        &self,
        placed: Vec<(&str, SentencePlace)>,
        repos: &[Repo],
    ) -> Vec<WithoutWork> {
        let placed = placed.into_iter().filter_map(|(sentence, place)| {
            let why = match place {
                SentencePlace::Settled => NoWork::Settled,
                SentencePlace::NoWish => NoWork::NoWish,
                SentencePlace::NotBuilt(_) | SentencePlace::Follows => return None,
            };
            let text = self.reader.line(sentence, repos)?;
            Some(WithoutWork { text, why })
        });
        placed.collect()
    }

    /// How far a word is with `reader`, the member with session `session`, which it reached at `came` and who read it at
    /// `read`.
    fn stands(
        &self,
        reader: &WordReader,
        session: &str,
        came: At,
        read: Option<At>,
    ) -> Stands {
        let by = reader.member.clone();
        if !reader.read {
            return Stands::Sent {
                to: by,
                since: came,
            };
        }
        let row = self.staff.iter().find(|row| row.session == session);
        let role = row.and_then(|row| self.reader.line(&row.role, &[]));
        let turn = row
            .filter(|row| row.state == Presence::Working)
            .and_then(|row| row.since);
        match read {
            Some(since) if turn.is_some_and(|began| began <= since) => {
                Stands::Writing { by, role, since }
            }
            since => Stands::Taken { by, role, since },
        }
    }

    fn until(&self, until: &Until) -> Option<Line> {
        match until {
            Until::Answer(_) => self.reader.line("an answer", &[]),
            Until::Settled(pr) => self.reader.line(&pr.to_string(), &[]),
            Until::Past(time) => self.reader.line(time, &[]),
            Until::Need(need) => self.reader.line(&need.text, &[]),
        }
    }

    fn passage(&self, text: &str, beside: &[&str], repos: &[Repo]) -> Option<Passage> {
        Passage::of(text, beside, &self.reader.screen, repos).ok()
    }
}
