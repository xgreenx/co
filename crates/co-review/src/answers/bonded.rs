//! The other side of each bond of a change: a row of another repository with which its row does one thing. Its author
//! says what of it they compared, and at which commit.

use std::fmt;

use co_core::{
    Decision,
    PrState,
    PullRequestRef,
    Sha,
    ShortSha as _,
    TaskId,
    VerdictAct,
};
use co_github::GitHub;
use co_ledger::LogError;
use co_store::{
    store::ReadStore,
    task::{
        Of,
        Tasks,
    },
};
use indexmap::{
    IndexMap,
    IndexSet,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    AnswerLog,
    Answered,
    AskedAt,
    AskedHead,
    AskedHere,
    AskedLine,
    AskedPlace,
    AskedPoint,
    Grounds,
    Question,
    RowBody,
    SetName,
};
use crate::{
    bonds::Bond,
    company::{
        Company,
        CompanyError,
    },
    outside::{
        CallId,
        CallKind,
        QuestionName,
    },
    sets::Questions,
};

/// The other side of a bond, as an author is asked about it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedBond {
    /// The other row and its request, by which a later head knows it. An earlier version reads these fields as a line's.
    #[serde(flatten)]
    known: AskedLine,
    /// What both hold to.
    shares: String,
    /// The newest commit of the request: its open head, or what its merge made. None while the row has no request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<Sha>,
    /// Whether that request merged.
    #[serde(default)]
    merged: bool,
    /// The head that its merge took in, which holds the same change as the commit it made; none for an open one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<Sha>,
}

/// The request of a bond's other row, at its newest commit.
struct Request<'r> {
    link: &'r PullRequestRef,
    commit: Sha,
    /// The head it merged; none while it is open.
    merged: Option<Sha>,
}

/// How the other sides are read for a head's questions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Sides {
    /// Each at its newest commit.
    Newest,
    /// One that was put before at the commit it was put with, which is what its author saw.
    AsPut,
    /// Not at all: nobody who reads the questions here is asked about them.
    Unread,
}

impl AskedBond {
    fn of(bond: &Bond, request: Option<Request<'_>>) -> AskedBond {
        AskedBond {
            known: AskedLine {
                id: CallId {
                    file: bond.with.to_string(),
                    text: request
                        .as_ref()
                        .map(|request| request.link.to_string())
                        .unwrap_or_default(),
                    nth: 1,
                },
                of: CallKind::fixed("bond"),
                line: 0,
                says: None,
            },
            shares: bond.what.clone(),
            merged: request
                .as_ref()
                .is_some_and(|request| request.merged.is_some()),
            head: request.as_ref().and_then(|request| request.merged.clone()),
            commit: request.map(|request| request.commit),
        }
    }

    /// What it is known by at a later head.
    pub(crate) fn id(&self) -> &CallId {
        &self.known.id
    }

    /// The commit it stands at.
    pub(crate) fn commit(&self) -> Option<&Sha> {
        self.commit.as_ref()
    }

    /// Whether what was compared at `compared` still speaks of it: that is where it stands, or the head that it merged.
    fn stands_at(&self, compared: Option<&Sha>) -> bool {
        compared == self.commit() || compared.is_some() && compared == self.head.as_ref()
    }

    /// Where GitHub shows what is new in it since `compared`: straight from that commit to this one, since a squashed
    /// merge does not follow from the head it merged.
    fn since(&self, compared: &Sha) -> Option<String> {
        let link: PullRequestRef = self.known.id.text.parse().ok()?;
        let newest = self.commit()?;
        Some(format!(
            "https://github.com/{}/compare/{compared}..{newest}",
            link.repo
        ))
    }
}

impl fmt::Display for AskedBond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CallId { file, text, .. } = &self.known.id;
        write!(f, "{file} shares {}: ", self.shares)?;
        match &self.commit {
            Some(commit) if self.merged => {
                write!(f, "{text}, merged as {}", commit.short_sha())
            }
            Some(commit) => write!(f, "{text} at {}", commit.short_sha()),
            None => f.write_str("it has no request yet, so its row tells"),
        }
    }
}

/// An answer about a bond whose other side has moved since.
#[derive(Clone, Debug)]
pub(crate) struct Moved {
    /// The number of its place.
    pub(crate) place: usize,
    pub(crate) question: QuestionName,
    /// The other side as it stands now.
    bond: AskedBond,
    /// The commit it was compared at.
    compared: Sha,
}

impl fmt::Display for Moved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}. {}. You compared it at {}, which is no longer its newest commit",
            self.place,
            self.bond,
            self.compared.short_sha()
        )?;
        match self.bond.since(&self.compared) {
            Some(since) => write!(f, "; what is new: {since}"),
            None => Ok(()),
        }
    }
}

/// The other side of a bond as it stands now, which somebody has yet to compare.
#[derive(Debug)]
struct Uncompared<'b> {
    bond: &'b AskedBond,
    /// The commit of it that they compared last.
    last: Option<&'b Sha>,
}

impl fmt::Display for Uncompared<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.bond.fmt(f)?;
        let Some(last) = self.last else {
            return Ok(());
        };
        write!(f, " (compared at {}", last.short_sha())?;
        if let Some(since) = self.bond.since(last) {
            write!(f, ", what is new: {since}")?;
        }
        f.write_str(")")
    }
}

/// What keeps a change from merging while the other side of a bond is not compared as it stands.
#[derive(Clone, Debug)]
pub(crate) struct Unfitting {
    pub(crate) why: String,
    pub(crate) by: Compares,
}

/// Who has to compare the other side of a bond.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compares {
    /// The author of the change.
    Author,
    /// A reviewer of it: the session of the one that compared it last, else of the one that approved the change last;
    /// none where neither is there.
    Reviewer(Option<String>),
}

impl AskedHere {
    /// What a head is asked once `sides`, the other sides of its bonds as they are now, stand among its places: `asked`,
    /// else `here`, what it was asked before. Each keeps its number. None where nothing is new.
    pub(crate) fn bonded(
        asked: Option<AskedHere>,
        here: Option<&AskedHere>,
        sides: Vec<AskedPoint>,
        read: Sides,
    ) -> Option<AskedHere> {
        match read {
            Sides::Unread => asked,
            Sides::Newest => {
                AskedHere::placed(asked, here, &SetName::bonds(), sides, true)
            }
            Sides::AsPut => {
                AskedHere::placed(asked, here, &SetName::bonds(), sides, false)
            }
        }
    }

    /// What a head is asked once `now`, the places of `set` as they stand, stand among its places: `asked`, else `here`,
    /// what it was asked before. A place of `set` asked before keeps its number, and is taken as it stands now where
    /// `newest`; one that is not among `now` any more is asked no more, and one new among them comes last. None where
    /// nothing is new.
    pub(crate) fn placed(
        asked: Option<AskedHere>,
        here: Option<&AskedHere>,
        set: &SetName,
        now: Vec<AskedPoint>,
        newest: bool,
    ) -> Option<AskedHere> {
        let is_new = asked.is_some();
        // The answers that ended at this head ended with its first line; one given since stands.
        let before = asked.or_else(|| {
            here.map(|here| AskedHere {
                lost: Vec::new(),
                ..here.clone()
            })
        })?;
        let mut now = now;
        let mut points = Vec::new();
        for point in &before.points {
            if point.set != *set {
                points.push(point.clone());
                continue;
            }
            let same = |side: &AskedPoint| side.place.id() == point.place.id();
            if let Some(at) = now.iter().position(same) {
                let stands = now.remove(at);
                points.push(match newest {
                    true => stands,
                    false => point.clone(),
                });
            }
        }
        points.extend(now);
        (is_new || points != before.points).then_some(AskedHere { points, ..before })
    }

    /// Its places that are other sides of bonds.
    pub(crate) fn bonds(&self) -> impl Iterator<Item = &AskedPoint> {
        self.points
            .iter()
            .filter(|point| point.set == SetName::bonds())
    }
}

impl AskedHead {
    /// The commit at which `question` puts the other side of a bond.
    pub(crate) fn side_of(&self, question: &Question) -> Option<&Sha> {
        self.points.iter().find_map(|(place, asked)| match place {
            AskedPlace::Bond(bond) if asked.iter().any(|(one, _)| one == question) => {
                bond.commit()
            }
            _ => None,
        })
    }
}

impl AnswerLog {
    /// The author's newest answer to `question`, at whichever head.
    fn newest(&self, question: &Question) -> Option<&Answered> {
        let answers = self.0.iter().rev().filter_map(|row| match &row.body {
            RowBody::Answered { answers } => Some(answers.iter().rev()),
            _ => None,
        });
        answers.flatten().find(|answer| answer.to == *question)
    }

    /// Those of `sides`, the other sides of bonds as they are now, that somebody has not compared at the commit each stands
    /// at, where `newest` gives the newest answer to a question by the commit it speaks of.
    fn uncompared<'b>(
        sides: &'b [AskedPoint],
        newest: impl Fn(&Question) -> Option<Option<&'b Sha>>,
    ) -> Vec<Uncompared<'b>> {
        let mut left = Vec::new();
        for point in sides {
            let AskedPlace::Bond(bond) = &point.place else {
                continue;
            };
            for name in &point.questions {
                let last = newest(&point.question(name));
                if !last.is_some_and(|last| bond.stands_at(last)) {
                    let last = last.flatten();
                    left.push(Uncompared { bond, last });
                }
            }
        }
        left
    }

    /// The reviewers that compared other sides, each with the act it did so by, those that did so last first; only those
    /// whose word `counts`.
    fn compared_by(
        &self,
        counts: impl Fn(&str, Option<VerdictAct>) -> bool,
    ) -> IndexSet<(&str, Option<VerdictAct>)> {
        let rows = self.0.iter().rev();
        rows.filter_map(|row| match &row.body {
            RowBody::SidesAnswered { act, .. } => Some((row.session.as_str(), *act)),
            _ => None,
        })
        .filter(|(session, act)| counts(session, *act))
        .collect()
    }

    /// The newest answer about each bond in `asked` whose other side stands at another commit than it was compared at.
    pub(crate) fn moved(&self, asked: &AskedHere) -> Vec<Moved> {
        let mut moved = Vec::new();
        for (place, point) in (1..).zip(&asked.points) {
            let AskedPlace::Bond(bond) = &point.place else {
                continue;
            };
            for name in &point.questions {
                let newest = self.newest(&point.question(name));
                let compared = newest.and_then(|answer| answer.compared.as_ref());
                if let Some(compared) = compared.filter(|at| !bond.stands_at(Some(at))) {
                    moved.push(Moved {
                        place,
                        question: name.clone(),
                        bond: bond.clone(),
                        compared: compared.clone(),
                    });
                }
            }
        }
        moved
    }
}

/// The other sides of a change's bonds as its author was last asked about them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuthorsSides(pub Vec<AskedBond>);

impl AuthorsSides {
    /// Those of the pull request `pr` by the log in the folder of `task_id`; none where its author was asked about none.
    pub fn of(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
        pr: &PullRequestRef,
    ) -> Result<AuthorsSides, LogError> {
        let log = AnswerLog::of(tasks, task_id, pr)?;
        let asked = log.0.iter().rev().find_map(|row| match &row.body {
            RowBody::Asked(asked) => Some(asked),
            _ => None,
        });
        let points = asked.into_iter().flat_map(AskedHere::bonds);
        let sides = points.filter_map(|point| match &point.place {
            AskedPlace::Bond(bond) => Some(bond.clone()),
            _ => None,
        });
        Ok(AuthorsSides(sides.collect()))
    }
}

/// What a reviewer compared of the other side of a bond.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct SideAnswered {
    /// The question, the one that the author answers.
    #[serde(flatten)]
    to: Question,
    #[serde(flatten)]
    grounds: Grounds,
    /// The commit of the other side that the reviewer was shown; none while its row had no request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compared: Option<Sha>,
    /// The number of the review's finding it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding: Option<usize>,
}

impl AskedPoint {
    /// The commit at which it puts the other side of a bond.
    fn side(&self) -> Option<&Sha> {
        match &self.place {
            AskedPlace::Bond(bond) => bond.commit(),
            _ => None,
        }
    }

    /// Whether what was compared at `compared` still speaks of the other side it puts.
    fn is_put_as(&self, compared: Option<&Sha>) -> bool {
        match &self.place {
            AskedPlace::Bond(bond) => bond.stands_at(compared),
            _ => compared.is_none(),
        }
    }

    /// The answer `grounds` to its question `name`, for the commit it was put at.
    pub(crate) fn compared(
        &self,
        name: &QuestionName,
        grounds: Grounds,
        finding: Option<usize>,
    ) -> SideAnswered {
        SideAnswered {
            to: self.question(name),
            grounds,
            compared: self.side().cloned(),
            finding,
        }
    }
}

impl AnswerLog {
    /// The other sides that were put last to `session` at `sha`; none where none was.
    pub(crate) fn sides_put(&self, session: &str, sha: &Sha) -> Option<&Vec<AskedPoint>> {
        self.0.iter().rev().find_map(|row| match &row.body {
            RowBody::SidesPut { points, .. }
                if row.session == session && row.sha == *sha =>
            {
                Some(points)
            }
            _ => None,
        })
    }

    /// What `session` compared by `act`, its newest answer about each other side.
    pub(crate) fn sides_answered(
        &self,
        (session, act): (&str, Option<VerdictAct>),
    ) -> Vec<&SideAnswered> {
        let mine = self.0.iter().filter(|row| row.session == session);
        let answers = mine.filter_map(|row| match &row.body {
            RowBody::SidesAnswered {
                answers, act: by, ..
            } if *by == act => Some(answers),
            _ => None,
        });
        let newest: IndexMap<&Question, &SideAnswered> = answers
            .flatten()
            .map(|answer| (&answer.to, answer))
            .collect();
        newest.into_values().collect()
    }

    /// Those of `sides` that `who`, a session by an act, has not compared at the commit they stand at.
    pub(crate) fn open_to(
        &self,
        who: (&str, Option<VerdictAct>),
        sides: Vec<AskedPoint>,
    ) -> Vec<AskedPoint> {
        let answers = self.sides_answered(who);
        let is_open = |point: &AskedPoint| {
            point.questions.iter().any(|name| {
                let to = point.question(name);
                !answers.iter().any(|answer| {
                    answer.to == to && point.is_put_as(answer.compared.as_ref())
                })
            })
        };
        sides.into_iter().filter(is_open).collect()
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Why the change at `at` can't merge yet: the other side of a bond of its rows stands at a commit that its author has
    /// not compared, or that no reviewer has: one is enough. GitHub is asked for a change with a bond alone, and nobody is
    /// asked about one from outside the staff.
    pub(crate) fn unfitting(
        &self,
        github: &impl GitHub,
        at: AskedAt<'_>,
    ) -> Result<Vec<Unfitting>, CompanyError> {
        let (questions, _) = Questions::of_approve(self.build)?;
        let Some(asked) = questions.as_ref().and_then(Questions::bonds) else {
            return Ok(Vec::new());
        };
        if self.by_outsider(at)? {
            return Ok(Vec::new());
        }
        let sides = self.sides_of(github, at.pr, &asked.name)?;
        if sides.is_empty() {
            return Ok(Vec::new());
        }
        let store = self.store.as_ref();
        let log = AnswerLog::of(store, at.task_id, at.pr)?;
        let mut unfitting = Vec::new();
        let told = |left: &[Uncompared<'_>]| {
            let left: Vec<String> = left.iter().map(Uncompared::to_string).collect();
            left.join("; ")
        };
        let left = AnswerLog::uncompared(&sides, |question| {
            log.newest(question).map(|answer| answer.compared.as_ref())
        });
        if !left.is_empty() {
            let why = format!(
                "its author has yet to compare what it shares, as that stands now: {}: co pr link {} {}",
                told(&left),
                at.task_id,
                at.pr
            );
            unfitting.push(Unfitting {
                why,
                by: Compares::Author,
            });
        }
        // Read with all others, a task knows who wrote a part of the request by a row of theirs.
        let tasks = store.tasks()?;
        let task = tasks.iter().find(|task| task.id == at.task_id);
        let has_written = |session: &str| {
            let member = task.map_or(session, |task| task.member_id(session));
            tasks.has_written(at.pr, member)
        };
        // A review apart from the work counts, whoever gave it.
        let counts = |session: &str, act: Option<VerdictAct>| {
            act == Some(VerdictAct::Review) || !has_written(session)
        };
        let reviewers = log.compared_by(counts);
        let of_each = reviewers.iter().map(|who| {
            let answers = log.sides_answered(*who);
            AnswerLog::uncompared(&sides, |question| {
                let answer = answers.iter().find(|answer| answer.to == *question);
                answer.map(|answer| answer.compared.as_ref())
            })
        });
        let of_each: Vec<Vec<Uncompared<'_>>> = of_each.collect();
        // One reviewer that compared it as it stands is enough: a push there would else call each of them.
        if !of_each.iter().any(Vec::is_empty) {
            let left = match of_each.into_iter().next() {
                Some(of_last) => of_last,
                None => AnswerLog::uncompared(&sides, |_| None),
            };
            let why = format!(
                "a reviewer has yet to compare what it shares, as that stands now: {}: co pr diff {} shows it, and the \
                 verdict given again with its `bonds` says what was compared",
                told(&left),
                at.pr
            );
            let subject = at.pr.into();
            let thread = task.map(|task| task.thread(&subject)).unwrap_or_default();
            let approved = thread.iter().rev().find(|entry| {
                let review = entry.review();
                review.is_some_and(|review| {
                    review.decision == Decision::Approve
                        && counts(&entry.event.session, review.act)
                })
            });
            let approved = approved.map(|entry| entry.event.session.as_str());
            let last = reviewers.first().map(|(session, _)| *session).or(approved);
            let last = last.map(str::to_owned);
            unfitting.push(Unfitting {
                why,
                by: Compares::Reviewer(last),
            });
        }
        Ok(unfitting)
    }

    /// The other sides of the bonds of the rows that `pr` is for, each with `question`: a place for each request of the
    /// other row that is open or merged, or the row alone where it has none. A row that no plan has any more is none of
    /// them, and one of another task whose texts stay with its members is not told of.
    pub(crate) fn sides_of(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        question: &QuestionName,
    ) -> Result<Vec<AskedPoint>, CompanyError> {
        let tasks = self.store.as_ref().tasks()?.tasks;
        let closed = self.build.closed_tasks()?;
        let mut bonds: Vec<Bond> = Vec::new();
        for task in tasks
            .iter()
            .filter(|task| !task.rows_of(pr, Of::Any).is_empty())
        {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let of_task = self.bonds_of(&id)?;
            for bond in task
                .rows_of(pr, Of::Any)
                .iter()
                .flat_map(|row| of_task.of(row))
            {
                let other = &bond.with.task;
                let is_told = *other == id || closed.named(other.as_str()).is_none();
                if !bond.gone && is_told && !bonds.contains(bond) {
                    bonds.push(bond.clone());
                }
            }
        }
        let requests = |bond: &Bond| -> Vec<PullRequestRef> {
            let other = tasks.iter().find(|task| task.id == bond.with.task.as_str());
            let named = other.into_iter().flat_map(|task| {
                let named = task.requests_of(&bond.with.row, Of::Work);
                named.filter_map(|name| task.shown_by(name))
            });
            named.filter(|one| *one != pr).cloned().collect()
        };
        let sides: Vec<(&Bond, Vec<PullRequestRef>)> =
            bonds.iter().map(|bond| (bond, requests(bond))).collect();
        let named: Vec<PullRequestRef> = sides
            .iter()
            .flat_map(|(_, requests)| requests)
            .cloned()
            .collect();
        let stand = match named.is_empty() {
            true => Default::default(),
            false => github.settlements(&named)?.whole()?,
        };
        let mut points: Vec<AskedPoint> = Vec::new();
        for (bond, requests) in &sides {
            let live = requests.iter().filter_map(|link| {
                let stands = stand
                    .get(link)
                    .filter(|stands| stands.state != PrState::Closed)?;
                let made = stands.commit.as_ref().unwrap_or(&stands.head);
                Some(Request {
                    link,
                    commit: made.clone(),
                    merged: (stands.state == PrState::Merged)
                        .then(|| stands.head.clone()),
                })
            });
            let mut places: Vec<AskedBond> = live
                .map(|request| AskedBond::of(bond, Some(request)))
                .collect();
            if places.is_empty() {
                places.push(AskedBond::of(bond, None));
            }
            for mut place in places {
                // Two rows may share two things.
                let same = |point: &&AskedPoint| match &point.place {
                    AskedPlace::Bond(before) => {
                        let (before, id) = (before.id(), place.id());
                        before.file == id.file && before.text == id.text
                    }
                    _ => false,
                };
                place.known.id.nth += points.iter().filter(same).count();
                points.push(AskedPoint {
                    set: SetName::bonds(),
                    place: AskedPlace::Bond(place),
                    questions: vec![question.clone()],
                });
            }
        }
        Ok(points)
    }
}
