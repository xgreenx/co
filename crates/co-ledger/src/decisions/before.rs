//! An older decision of the owner's in the place of a question: what a program checks of it, the later words on its subject, and
//! the word of the second person who says whether the two speak of the same thing.

use std::{
    collections::BTreeSet,
    fmt,
    ops::Range,
    str::FromStr,
};

use co_core::{
    Approvals,
    At,
    DecisionId,
    DifferenceId,
    OneLine as _,
    Refusal,
    Repo,
    TaskId,
    company::OWNER,
};
use co_store::{
    Row as PlanRow,
    difference::{
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
    },
    task::{
        Of,
        Task,
        Tasks,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Clean as _,
    Decision,
    Difference,
    DifferencePlans,
    Hold,
    Ledger,
    Level,
    Line,
    Moment,
    Over,
    Proof,
    Reach,
    Reader,
    Row,
    RowText,
    Texts,
    point::found,
    word::SaysError,
};
use crate::{
    log::Version,
    projects::Projects,
    signature::Signature,
    terms::Terms,
};

/// What stands before the older decision, behind a difference.
const BY: &str = "; by ";
/// What stands between its words and why they fit.
const FITS: &str = "; fits: ";
/// How many later decisions each of the two searches gives.
const NEAR: usize = 4;

/// An older decision that is said to settle a difference, so that the owner is not asked again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    /// The decision.
    pub decision: DecisionId,
    /// The owner's words there.
    pub words: String,
    /// Why they fit, as whoever gave the difference says.
    pub fits: String,
}

impl fmt::Display for Before {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}{FITS}{}", self.decision, self.words, self.fits)
    }
}

impl FromStr for Before {
    type Err = SaysError;

    /// `P-0001=<its words>; fits: <why>`.
    fn from_str(text: &str) -> Result<Before, SaysError> {
        let read = || {
            let (decision, rest) = text.split_once('=')?;
            let (words, fits) = rest.rsplit_once(FITS)?;
            let [words, fits] = [words, fits].map(|text| text.one_line());
            let whole = !words.is_empty() && !fits.is_empty();
            whole.then_some(Before {
                decision: decision.trim().parse().ok()?,
                words,
                fits,
            })
        };
        read().ok_or_else(|| SaysError::Before(text.to_owned()))
    }
}

impl Before {
    /// `text` without the older decision that stands behind it, and that one; `; by` before anything but a decision is a part of
    /// the text.
    pub(crate) fn behind(text: &str) -> Result<(&str, Option<Before>), SaysError> {
        let names_one = |rest: &str| {
            let named = rest.split_once('=').map(|(named, _)| named.trim());
            named.is_some_and(|named| named.parse::<DecisionId>().is_ok())
        };
        let mut places = text.match_indices(BY).map(|(at, by)| (at, at + by.len()));
        match places.find(|(_, rest)| names_one(&text[*rest..])) {
            Some((at, rest)) => Ok((&text[..at], Some(text[rest..].parse()?))),
            None => Ok((text, None)),
        }
    }
}

/// What a second person said of an older decision that is to settle a difference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fits {
    /// The difference.
    pub difference: DifferenceId,
    /// The older decision.
    pub decision: DecisionId,
    /// Why it may not fit; none where it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doubt: Option<String>,
    /// Who said so.
    pub by: String,
    /// When.
    pub at: At,
}

impl Fits {
    /// The line of the log that records it.
    pub fn line(&self) -> Line {
        Line {
            v: Version,
            row: Row::Fits(self.clone()),
        }
    }
}

/// A row of a plan, with the repositories that an older decision has to cover for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowWork {
    /// Its text.
    pub text: RowText,
    /// The repositories that it works in, and those of its requests but of a design, which holds none of its work.
    pub repos: Vec<Repo>,
}

impl RowWork {
    /// That of `row` of `task`, which is `id`.
    pub fn of(id: &TaskId, task: &Task, row: &PlanRow) -> RowWork {
        let mut repos = task.works_in(row);
        let requests = task.requests_of(row.id(), Of::Work);
        for request in requests.filter_map(|change| task.shown_by(change)) {
            if !repos.contains(&request.repo) {
                repos.push(request.repo.clone());
            }
        }
        RowWork {
            text: RowText::of(id, row),
            repos,
        }
    }
}

/// Where the quoted words stand in the message of the older decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoted {
    /// In the decision's own words.
    Own,
    /// Beside them, in no decision's own words.
    Beside,
}

/// How far the work is that an older decision is held against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    /// Something is left to do by it.
    Open,
    /// Nothing is.
    Done,
}

impl Progress {
    /// Whether an older decision that is `over` settles nothing here. What was done by it stays settled once its own rows or task are
    /// done as well.
    fn is_ended_by(self, over: &Over) -> bool {
        match (self, over) {
            (Progress::Done, Over::Rows | Over::Task) => false,
            (Progress::Done, _) | (Progress::Open, _) => true,
        }
    }
}

/// What an older decision is held against at a moment: the plans, the calendar and the projects.
pub struct Scales<'a, 't, T: Tasks + ?Sized> {
    /// The decisions.
    pub ledger: &'a Ledger,
    /// The moment.
    pub moment: &'a Moment<'t, T>,
    /// The project of each repository.
    pub projects: &'a Projects,
}

impl<T: Tasks + ?Sized> Scales<'_, '_, T> {
    /// Where the words of `before` stand, in the place of a question about `order`. Refused where the decision does not hold, was
    /// a go for one act, is not older than the order, or has nothing that shows its words but whoever recorded them, and where the
    /// owner did not say the quoted ones or said them in another decision.
    pub fn quoted(&self, order: &Decision, before: &Before) -> Result<Quoted, Refusal> {
        self.quoted_at(order, before, Progress::Open)
    }

    fn quoted_at(
        &self,
        order: &Decision,
        before: &Before,
        progress: Progress,
    ) -> Result<Quoted, Refusal> {
        let (ledger, id) = (self.ledger, before.decision);
        let older = ledger.known(id)?;
        match ledger.hold(older, self.moment) {
            Hold::Over(why) if progress.is_ended_by(&why) => {
                return Err(Refusal::new(format!(
                    "{id} settles nothing here: it is over, {why}"
                )));
            }
            Hold::Unsorted => {
                return Err(Refusal::new(format!(
                    "{id} settles nothing here: nobody has said for whom it holds"
                )));
            }
            Hold::Holds | Hold::Over(_) => {}
        }
        if !older.is_before(order) {
            return Err(Refusal::new(format!(
                "{id} settles nothing here: {OWNER} did not say it before {}",
                order.id
            )));
        }
        if ledger.proof(older) == Proof::Unknown && older.source.cited()?.is_none() {
            return Err(Refusal::new(format!(
                "{id} settles nothing here: that {OWNER} said its words is not proven, and {} is no line of the store",
                older.source
            )));
        }
        if found(&older.words, &before.words).is_some() {
            return Ok(Quoted::Own);
        }
        let typed = ledger.typed(older, self.moment.tasks())?;
        let Some(quoted) = found(&typed, &before.words) else {
            return Err(Refusal::new(format!(
                "{OWNER} did not say “{}” in {id}: quote the words as `co decision show {id}` prints them, and never our question",
                before.words
            )));
        };
        let touches =
            |place: Range<usize>| place.start < quoted.end && quoted.start < place.end;
        let every = ledger.every().into_values();
        let mut others = every.filter(|other| {
            other.id != id && ledger.stands_on(other) == ledger.stands_on(older)
        });
        let owner_of = others.find(|other| {
            other.words != typed && found(&typed, &other.words).is_some_and(touches)
        });
        match owner_of {
            None => Ok(Quoted::Beside),
            Some(other) => {
                let state = match ledger.hold(other, self.moment) {
                    Hold::Over(why) => format!("which is over, {why}"),
                    Hold::Holds | Hold::Unsorted => {
                        "so name that one where it settles this".to_owned()
                    }
                };
                Err(Refusal::new(format!(
                    "“{}” are words of {}, {state}, and not of {id}",
                    before.words, other.id
                )))
            }
        }
    }

    /// Whether `level` holds for each of `repos`.
    fn covers_repos(&self, level: &Level, repos: &[Repo]) -> bool {
        let covers = |repo: &Repo| match level {
            Level::Company => true,
            Level::Project(name) => self.projects.of_repo(repo).any(|one| one == name),
            Level::Repository(own) => own == repo,
            Level::Task { .. } => false,
        };
        !repos.is_empty() && repos.iter().all(covers)
    }

    /// Whether `older` holds for `row` and for every repository of it.
    pub fn covers_row(&self, older: &Decision, row: &RowWork) -> bool {
        match older.reach.as_ref().map(Reach::level) {
            Some(Level::Task { task, rows }) => {
                let of = &row.text.row;
                *task == of.task
                    && (rows.is_empty()
                        || rows.iter().any(|one| one.to_string() == of.row))
            }
            Some(Level::Company) => true,
            Some(level) => self.covers_repos(level, &row.repos),
            None => false,
        }
    }

    /// Whether `older` reaches at least as far as `order`.
    pub fn covers_order(&self, older: &Decision, order: &Decision) -> bool {
        let levels = [older, order].map(|one| one.reach.as_ref().map(Reach::level));
        match levels {
            [Some(Level::Company), _] => true,
            [
                Some(Level::Task { task, rows }),
                Some(Level::Task {
                    task: of,
                    rows: asked,
                }),
            ] => {
                task == of
                    && (rows.is_empty()
                        || !asked.is_empty()
                            && asked.iter().all(|row| rows.contains(row)))
            }
            [Some(wide), Some(Level::Task { task, .. })] => {
                let task = self.moment.tasks().shared(task.as_str());
                task.is_ok_and(|task| self.covers_repos(wide, &task.repos))
            }
            [Some(wide), Some(Level::Repository(repo))] => {
                self.covers_repos(wide, std::slice::from_ref(repo))
            }
            [Some(wide), Some(same)] => wide == same,
            [None, _] | [_, None] => false,
        }
    }

    /// Refused unless `before` may stand in the place of a question about `difference` on each of `rows`, or on the whole order
    /// where there is none.
    pub fn check(
        &self,
        difference: &Difference,
        before: &Before,
        rows: &[RowWork],
    ) -> Result<Quoted, Refusal> {
        self.check_at(difference, before, rows, Progress::Open)
    }

    fn check_at(
        &self,
        difference: &Difference,
        before: &Before,
        rows: &[RowWork],
        progress: Progress,
    ) -> Result<Quoted, Refusal> {
        let order = self.ledger.known(difference.id.order)?;
        let quoted = self.quoted_at(order, before, progress)?;
        let older = self.ledger.known(before.decision)?;
        let whole = difference.not_built || rows.is_empty();
        let uncovered = match whole {
            true => {
                (!self.covers_order(older, order)).then(|| format!("all of {}", order.id))
            }
            false => {
                let mut rows = rows.iter();
                let missed = rows.find(|row| !self.covers_row(older, row));
                missed.map(|row| row.text.row.to_string())
            }
        };
        match uncovered {
            None => Ok(quoted),
            Some(what) => {
                let reach = older.reach.as_ref().map(|reach| reach.level().to_string());
                Err(Refusal::new(format!(
                    "{} holds for {}, which does not cover {what}",
                    older.id,
                    reach.unwrap_or_default()
                )))
            }
        }
    }

    /// How `difference` stands on `rows`, or on its order where there is none, where the owner's answers say `told`: a question
    /// that is out counts before an older decision.
    pub fn stand(
        &self,
        difference: &Difference,
        rows: &[RowWork],
        told: DifferenceState,
    ) -> DifferenceStand {
        self.stand_at(difference, rows, told, Progress::Open)
    }

    /// How `difference` stands by `plans`, for a reader of finished work too: on its open rows, or where none is left on those that are
    /// done. None where nothing rests on it: no row has it any more, or its work is over and no second person spoke.
    pub fn stand_by(
        &self,
        difference: &Difference,
        plans: &DifferencePlans,
        told: DifferenceState,
    ) -> Option<DifferenceStand> {
        let (ledger, works) = (self.ledger, self.ledger.works_of(difference, plans));
        let needed = ledger.is_needed(difference, plans, self.moment);
        let (rows, progress) = match (works.open.is_empty(), works.done.is_empty()) {
            (false, _) => (works.open, Progress::Open),
            (true, false) => (works.done, Progress::Done),
            (true, true) if needed => (Vec::new(), Progress::Open),
            (true, true)
                if told == DifferenceState::NotAsked
                    && ledger.is_for_rows(difference) =>
            {
                return None;
            }
            (true, true) => (Vec::new(), Progress::Done),
        };
        let stand = self.stand_at(difference, &rows, told, progress);
        (needed || stand != DifferenceStand::Unconfirmed).then_some(stand)
    }

    fn stand_at(
        &self,
        difference: &Difference,
        rows: &[RowWork],
        told: DifferenceState,
        progress: Progress,
    ) -> DifferenceStand {
        let Some(before) = &difference.by else {
            return DifferenceStand::Asked(told);
        };
        if told != DifferenceState::NotAsked {
            return DifferenceStand::Asked(told);
        }
        let fits = self.ledger.fits_of(difference.id);
        let doubted = fits.is_some_and(|fits| fits.doubt.is_some());
        if doubted || self.check_at(difference, before, rows, progress).is_err() {
            return DifferenceStand::Lapsed;
        }
        match fits {
            Some(_) => DifferenceStand::Settled,
            None => DifferenceStand::Unconfirmed,
        }
    }
}

/// All that a second person reads before they say whether an older decision settles a difference, as one reader may have it.
#[derive(Clone, Debug)]
pub struct Case<'l> {
    /// The difference.
    pub difference: &'l Difference,
    /// The older decision, as it is quoted.
    pub before: &'l Before,
    /// The older decision.
    pub older: &'l Decision,
    /// The newer one, whose words the difference is from.
    pub order: &'l Decision,
    /// The texts of the older one.
    pub older_texts: Texts,
    /// The texts of the order.
    pub order_texts: Texts,
    /// How sure it is that the owner typed the words of the older one.
    pub older_proof: Proof,
    /// The same of the order.
    pub order_proof: Proof,
    /// Where the quoted words stand, or why the older one settles nothing by now.
    pub quoted: Result<Quoted, Refusal>,
    /// Later decisions near to the subject, each with its words.
    pub later: Vec<(&'l Decision, Texts)>,
}

impl Decision {
    /// Whether the owner said it before `other`, as far as their times tell.
    fn is_before(&self, other: &Decision) -> bool {
        let start = other.said.start();
        self.said
            .end()
            .zip(start)
            .is_some_and(|(end, start)| end <= start)
    }
}

impl Ledger {
    /// What a second person said of the older decision behind `difference`; none while nobody did.
    pub fn fits_of(&self, difference: DifferenceId) -> Option<&Fits> {
        self.fits.iter().find(|fits| fits.difference == difference)
    }

    /// The differences from `order` that the owner said no to, where their answers are `told`.
    pub fn refused(
        &self,
        order: DecisionId,
        told: &DifferenceStates,
    ) -> Vec<&Difference> {
        let given = self.differences(order);
        given
            .filter(|one| told.of(one.id) == DifferenceState::Refused)
            .collect()
    }

    /// Who gave `difference`.
    pub fn giver(&self, difference: DifferenceId) -> Option<&str> {
        let mut words = self.words_on(difference.order);
        let given =
            words.find(|word| word.otherwise.iter().any(|one| one.id == difference));
        given.map(|word| word.by.as_str())
    }

    /// The decisions that are nearest to the subject of `older`, whatever they are for and whether or not they still hold, but
    /// `order`, those on the message of `older` and those known to be from before it. One of the same day without a time may be
    /// later. They are nearest to what the older one says in `words`, and to what the newer order says, in turn. The older words
    /// alone miss a later one that says the same in other words.
    pub fn later(
        &self,
        older: &Decision,
        words: &str,
        order: &Decision,
    ) -> Vec<&Decision> {
        let message = self.stands_on(older);
        let after = self.every().into_values().filter(|one| {
            one.id != order.id && !one.is_before(older) && self.stands_on(one) != message
        });
        let after = after.map(|one| {
            let said = Terms::of(&format!("{} {}", one.settles, one.words));
            (one, said)
        });
        let after: Vec<(&Decision, Terms)> = after.collect();
        let near = |text: &str| {
            let records = after.iter().map(|(one, said)| (one.id, *one, said));
            let near = Terms::of(text).weighed(records).into_iter();
            near.map(|near| near.record).take(NEAR).collect::<Vec<_>>()
        };
        let by_older = near(&format!("{words} {}", older.settles));
        let by_order = near(&format!("{} {}", order.settles, order.words));
        let mut told = BTreeSet::new();
        let in_turn = (0..NEAR).flat_map(|at| [by_older.get(at), by_order.get(at)]);
        in_turn
            .flatten()
            .filter(|one| told.insert(one.id))
            .copied()
            .collect()
    }

    /// The decisions whose texts a second person reads before they speak of `difference`; none where no older decision is said to
    /// settle it.
    pub(crate) fn to_read(&self, difference: &Difference) -> Option<Vec<&Decision>> {
        let before = difference.by.as_ref()?;
        let older = self.recorded(before.decision)?;
        let order = self.recorded(difference.id.order)?;
        let later = self.later(older, &before.words, order);
        Some([older, order].into_iter().chain(later).collect())
    }

    /// The case of the difference `id` for `reader`; none where no older decision is said to settle it.
    pub fn case<'l>(
        &'l self,
        id: DifferenceId,
        scales: &Scales<'_, '_, impl Tasks + ?Sized>,
        reader: &Reader<'_>,
    ) -> Option<Case<'l>> {
        let difference = self.difference(id)?;
        let before = difference.by.as_ref()?;
        let (older, order) = (self.recorded(before.decision)?, self.recorded(id.order)?);
        let tasks = scales.moment.tasks();
        let texts = |one: &Decision| self.texts(one, tasks, reader);
        let later = self.later(older, &before.words, order).into_iter();
        Some(Case {
            difference,
            before,
            older,
            order,
            older_texts: texts(older),
            order_texts: texts(order),
            older_proof: self.proof(older),
            order_proof: self.proof(order),
            quoted: scales.quoted(order, before),
            later: later.map(|one| (one, texts(one))).collect(),
        })
    }

    /// The word of a second person, signed `signature`, that the older decision behind the difference `id` fits, or why it may not,
    /// `doubt`. Refused where no older decision is said to settle it, where its sentence has another place by now, where somebody
    /// said so already, or where whoever signs gave the difference.
    pub fn fit(
        &self,
        id: DifferenceId,
        doubt: Option<&str>,
        Signature { by, at }: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<Fits, Refusal> {
        let difference = self
            .difference(id)
            .ok_or_else(|| Refusal::new(format!("nobody gave a difference {id}")))?;
        let before = difference.by.as_ref().ok_or_else(|| {
            Refusal::new(format!(
                "{id} names no older decision, so it waits for {OWNER} and for no second person"
            ))
        })?;
        if self.is_replaced(difference) {
            return Err(Refusal::new(format!(
                "{id} waits for nobody: its sentence has another place by now"
            )));
        }
        if let Some(said) = self.fits_of(id) {
            let what = if said.doubt.is_some() {
                "doubted"
            } else {
                "confirmed"
            };
            return Err(Refusal::new(format!("{} {what} {id} already", said.by)));
        }
        if self.giver(id) == Some(by) {
            return Err(Refusal::new(format!(
                "{id} is your own word: a second person confirms it"
            )));
        }
        let doubt = doubt.map(|doubt| doubt.one_line());
        if doubt.as_deref() == Some("") {
            return Err(Refusal::new("say why it may not fit"));
        }
        approvals.clean(doubt.as_deref().unwrap_or_default())?;
        Ok(Fits {
            difference: id,
            decision: before.decision,
            doubt,
            by: by.to_owned(),
            at,
        })
    }
}
