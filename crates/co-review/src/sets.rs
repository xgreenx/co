//! What the author and each reviewer of a change are asked: the author about each of its calls to other services
//! (`outside.toml`) and each place that a lint finds (`lints.toml`), and about the whole of it by what it touches (`questions.toml`, whose scopes `scopes.toml` tells), a
//! reviewer about the whole by its role. Both are asked about what the change reaches: the author about ways without a
//! test, a reviewer about traces.

use std::{
    borrow::Cow,
    collections::{
        BTreeSet,
        HashSet,
    },
};

use co_core::{
    Build,
    ConfigError,
    Globs,
    InScope,
    Positions,
    Refuses,
    Repo,
    RoleKey,
    ScopeName,
    Switches,
    checked_text,
};
use co_lints::{
    KeptError,
    KeptRules,
    LintMode,
    LintRules,
    LintsError,
    RepoChecks,
};
use indexmap::IndexSet;
use serde::Deserialize;
use thiserror::Error;

use crate::{
    answers::{
        AskedPlace,
        AskedPoint,
        SetName,
        TouchedLine,
        kept::AsksKept as _,
    },
    outside::{
        ChangedFile,
        Mode,
        OutsideCalls,
        OutsideCallsError,
        QuestionName,
    },
    scope::{
        HeadFiles,
        Scopes,
        Touched,
    },
};

/// The settings' name in the build folder.
const QUESTIONS: &str = "questions.toml";

/// `questions.toml`: sets of questions about a whole change, asked in the file's order.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionSets {
    /// What an author reads above the sets' questions.
    pub author: String,
    /// What a reviewer reads above the questions of its role.
    #[serde(default)]
    reviewer: String,
    /// How many questions stand before an author at one time, those about calls among them.
    asked_at_once: AtOnce,
    /// What is asked about each way up from the change to an entry point; none for nothing.
    #[serde(default)]
    ways: Option<WaysAsked>,
    /// What a reviewer is asked about each trace from a changed function to an entry point; none for nothing.
    #[serde(default)]
    traces: Option<WaysAsked>,
    /// What an author and each reviewer is asked about the other side of each bond of its rows; none for nothing.
    #[serde(default)]
    bonds: Option<BondsAsked>,
    /// What an author is asked about each point of the owner that a row of the change builds, which one reviewer judges;
    /// none for nothing.
    #[serde(default)]
    points: Option<PointsAsked>,
    /// What is told of the names that the change takes away or alters and that are used outside the code; none for nothing.
    #[serde(default)]
    uses: Option<UsesTold>,
    /// The sets.
    #[serde(default)]
    set: Vec<QuestionSet>,
}

impl Switches for QuestionSets {
    fn switches(&self) -> Positions {
        let QuestionSets {
            ways,
            traces,
            bonds,
            points,
            uses,
            author: _,
            reviewer: _,
            asked_at_once: _,
            set: _,
        } = self;
        let before = points.as_ref().and_then(|points| points.before.as_ref());
        [
            ("ways", ways.is_some()),
            ("traces", traces.is_some()),
            ("bonds", bonds.is_some()),
            ("points", points.is_some()),
            ("points.before", before.is_some()),
            ("uses", uses.is_some()),
        ]
        .map(|(key, is_on)| (key.to_owned(), is_on.into()))
        .into()
    }
}

/// What is asked about the ways from a change up to where a person or a program comes in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WaysAsked {
    /// About how many of them at most.
    pub(crate) most: usize,
    /// The question. One for a reviewer may name the ends of its trace: `{entry}` and `{changed}`.
    pub(crate) question: SetQuestion,
}

/// One question put once for each other side of a bond.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BondsAsked {
    /// The question, put once for each of them.
    question: SetQuestion,
}

/// What is asked about each point of the owner.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointsAsked {
    /// The question to the author of the change that builds it.
    question: SetQuestion,
    /// The question to whoever takes the row that builds it, before its code; none asks nothing there.
    #[serde(default)]
    before: Option<String>,
}

/// What is told of the names of a change that are used outside the code.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsesTold {
    /// About how many of them at most.
    pub(crate) most: usize,
    /// The files, in any repository, that tell what was: a name taken away stands there rightly.
    #[serde(default)]
    pub(crate) past: Globs,
}

/// How many questions are asked at one time.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AtOnce {
    /// Of a change of fewer than `lines` lines.
    small: usize,
    /// Of any other.
    large: usize,
    /// The added and removed lines from which a change is no small one.
    lines: u64,
    /// Of a reviewer; none for no limit.
    #[serde(default)]
    review: Option<OfReview>,
    /// How many of them are the first of the role, in its first review of a row of the plan.
    #[serde(default)]
    first: usize,
}

/// How many questions of its role a review is asked.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged, expecting = "`review` is a number of questions or \"half\"")]
enum OfReview {
    /// So many of those that fit the change.
    Questions(usize),
    /// A part of the role's list, filled up with questions of it that do not fit.
    Part(Part),
}

/// A part of a role's list.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    /// Half of it, the odd one with it.
    Half,
}

/// Questions asked together, once for a change.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionSet {
    /// Its name.
    name: SetName,
    /// The role whose reviewers it is put to; none for the author, or with `each_review` or `approve` for every reviewer.
    #[serde(default)]
    role: Option<RoleKey>,
    /// It is asked of a change in one of these.
    #[serde(default)]
    scopes: Vec<ScopeName>,
    /// Or of any change.
    #[serde(default)]
    any: bool,
    /// Each review that it fits is asked it, before all others: of its role, or of any where it names none. With scopes
    /// alone it is asked beside the half of the list, and of no change that it does not fit.
    #[serde(default)]
    each_review: bool,
    /// Each review that it fits is asked it too, and an approve alone waits for its answer, given at the approved head.
    #[serde(default)]
    approve: bool,
    /// Its questions.
    question: Vec<SetQuestion>,
}

/// A question of a set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetQuestion {
    /// Its name.
    pub name: QuestionName,
    /// Its words.
    pub text: String,
    /// The rule it asks for, a line of a file such as `<path>:<line>`.
    pub card: CardLine,
}

/// What the reviewers in a role are asked about a change.
#[derive(Clone, Debug)]
pub(crate) struct OfRole<'a> {
    /// The role's questions, in the file's order.
    pub(crate) all: Vec<RoleQuestion<'a>>,
    /// How many of the first the role's first review of a row is asked.
    pub(crate) first: usize,
    /// How many one review is asked.
    pub(crate) places: usize,
    /// Whether questions that do not fit the change take the places that are left.
    pub(crate) filled: bool,
}

/// A question for the reviewers of a change.
#[derive(Clone, Debug)]
pub(crate) struct RoleQuestion<'a> {
    /// Its name.
    pub(crate) name: &'a QuestionName,
    /// Its words.
    pub(crate) text: &'a str,
    /// The scopes of its set that the change is in; none for one asked of any change.
    pub(crate) scopes: Vec<&'a InScope>,
    /// Whether the change is in one, or it is asked of any.
    pub(crate) fits: bool,
    /// Whether each review that it fits is asked it.
    pub(crate) each_review: bool,
    /// Whether an approve alone waits for its answer, and for one given at the approved head.
    pub(crate) approve: bool,
}

/// A line of a file that holds a rule.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "String")]
pub struct CardLine(String);

checked_text!(
    CardLine,
    |text| {
        text.rsplit_once(':').is_some_and(|(file, line)| {
            let number = line.parse::<usize>();
            !file.is_empty() && number.is_ok_and(|number| number > 0)
        })
    },
    String,
    |text| format!("a card's line is `<path>:<line>`: {text:?}")
);

/// Settings of questions that do not read together.
#[derive(Debug, Error)]
pub enum QuestionsError {
    /// The settings of the calls.
    #[error(transparent)]
    Calls(#[from] OutsideCallsError),
    /// The settings of the lints.
    #[error(transparent)]
    Lints(#[from] LintsError),
    /// The checks that the repositories keep.
    #[error(transparent)]
    Kept(#[from] KeptError),
    /// A file is missing or does not parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Two questions have one name, or one text.
    #[error(
        "{QUESTIONS}: {set} asks {question}, whose name or text another question has"
    )]
    Twice {
        /// The set of the second.
        set: SetName,
        /// The second.
        question: QuestionName,
    },
    /// Two sets have one name, or a set has that of the calls, of the lints, of the kept checks, of the ways, of the traces, of the bonds or
    /// of the points.
    #[error("{QUESTIONS}: two sets are called {0}")]
    SameSet(SetName),
    /// It isn't said, or said twice, which changes a set is asked of.
    #[error("{QUESTIONS}: {0} names either scopes or `any = true`")]
    When(SetName),
    /// A set names a scope that is not there.
    #[error(
        "{QUESTIONS}: {set} names the scope {scope}, which scopes.toml does not hold"
    )]
    NoScope {
        /// The set.
        set: SetName,
        /// The scope.
        scope: ScopeName,
    },
}

impl Refuses for QuestionsError {}

/// The questions that a company's settings ask of a change.
#[derive(Debug)]
pub struct Questions {
    /// Those about its calls to other services; none where they are off.
    pub(crate) calls: Option<OutsideCalls>,
    /// Those about the whole of it.
    pub(crate) sets: Option<QuestionSets>,
    /// Those about what the lints find.
    pub(crate) lints: LintRules,
    /// The checks that the repository of the change keeps.
    pub(crate) kept: RepoChecks,
    scopes: Option<Scopes>,
}

impl Questions {
    /// The settings of the build folder that hold for every repository, each checked against the others; none where they ask
    /// nothing.
    pub fn of(build: &Build) -> Result<Option<Questions>, QuestionsError> {
        Questions::beside(build, RepoChecks::default())
    }

    /// The same for a change of `repo`, with the checks that it keeps.
    pub(crate) fn at(
        build: &Build,
        repo: &Repo,
    ) -> Result<Option<Questions>, QuestionsError> {
        Questions::beside(build, Questions::kept_in(build, Some(repo))?)
    }

    fn beside(
        build: &Build,
        kept: RepoChecks,
    ) -> Result<Option<Questions>, QuestionsError> {
        let calls = OutsideCalls::of(build)?;
        let (sets, scopes) = QuestionSets::of(build, calls.as_ref())?;
        let found = (LintRules::of(build)?, kept);
        Ok(Questions::on(calls, sets, scopes, found))
    }

    fn kept_in(build: &Build, repo: Option<&Repo>) -> Result<RepoChecks, KeptError> {
        let Some(repo) = repo else {
            return Ok(RepoChecks::default());
        };
        let rules = KeptRules::of(build)?;
        Ok(rules.of_repo(repo).cloned().unwrap_or_default())
    }

    /// The same for an approve or a merge, which wait for no set: sets that do not read are left out, with why.
    pub(crate) fn of_approve(
        build: &Build,
        repo: Option<&Repo>,
    ) -> Result<(Option<Questions>, Option<QuestionsError>), QuestionsError> {
        let calls = OutsideCalls::of(build)?;
        let ((sets, scopes), unread) = match QuestionSets::of(build, calls.as_ref()) {
            Ok(read) => (read, None),
            Err(why) => ((None, None), Some(why)),
        };
        let found = (LintRules::of(build)?, Questions::kept_in(build, repo)?);
        Ok((Questions::on(calls, sets, scopes, found), unread))
    }

    /// The settings that ask something.
    fn on(
        calls: Option<OutsideCalls>,
        sets: Option<QuestionSets>,
        scopes: Option<Scopes>,
        (lints, kept): (LintRules, RepoChecks),
    ) -> Option<Questions> {
        let calls = calls.filter(|calls| calls.mode != Mode::Off);
        let of_reach = |sets: &QuestionSets| {
            sets.ways.is_some()
                || sets.traces.is_some()
                || sets.bonds.is_some()
                || sets.points.is_some()
                || sets.uses.is_some()
        };
        let sets = sets.filter(|sets| !sets.set.is_empty() || of_reach(sets));
        let is_on =
            calls.is_some() || sets.is_some() || lints.ask() || !kept.checks.is_empty();
        is_on.then_some(Questions {
            calls,
            sets,
            lints,
            kept,
            scopes,
        })
    }

    /// Whether an approve may have to wait for answers.
    pub(crate) fn held(&self) -> bool {
        let mut kept = self.kept.checks.iter();
        self.holds_calls()
            || self.lints.hold()
            || kept.any(|check| check.strength >= LintMode::Ask)
            || self.owner_points().is_some()
    }

    fn holds_calls(&self) -> bool {
        self.calls
            .as_ref()
            .is_some_and(|calls| calls.mode == Mode::Held)
    }

    /// Whether an approve waits for the answer to `name` of `set`.
    pub(crate) fn holds(&self, set: &SetName, name: &QuestionName) -> bool {
        match set {
            set if *set == SetName::calls() => self.holds_calls(),
            set if *set == SetName::lints() => {
                self.lints.mode(name.as_str()) == LintMode::Ask
            }
            set if *set == SetName::kept() => {
                let check = self.kept.check(name.as_str());
                check.is_some_and(|check| check.strength >= LintMode::Ask)
            }
            set if *set == SetName::points() => self.owner_points().is_some(),
            _ => false,
        }
    }

    /// Whether a question is told by the files of a change.
    pub(crate) fn by_files(&self) -> bool {
        self.calls.is_some() || self.sets.is_some()
    }

    /// Whether the file at `path` is read for a question.
    pub(crate) fn reads(&self, path: &str) -> bool {
        self.calls.as_ref().is_some_and(|calls| calls.reads(path))
            || self
                .scopes
                .as_ref()
                .is_some_and(|scopes| scopes.reads(path))
    }

    /// What is asked about the ways up from a change.
    pub(crate) fn ways(&self) -> Option<&WaysAsked> {
        self.sets.as_ref()?.ways.as_ref()
    }

    /// What is asked about the traces of a change.
    pub(crate) fn traces(&self) -> Option<&WaysAsked> {
        self.sets.as_ref()?.traces.as_ref()
    }

    /// What is asked about the other side of each bond.
    pub(crate) fn bonds(&self) -> Option<&SetQuestion> {
        Some(&self.sets.as_ref()?.bonds.as_ref()?.question)
    }

    /// What is asked about each point of the owner that the change builds.
    pub(crate) fn owner_points(&self) -> Option<&SetQuestion> {
        Some(&self.sets.as_ref()?.points.as_ref()?.question)
    }

    /// What is told of the names of a change that are used outside the code.
    pub(crate) fn uses(&self) -> Option<&UsesTold> {
        self.sets.as_ref()?.uses.as_ref()
    }

    /// The files that tell what was, where a name taken away stands rightly.
    pub fn past(&self) -> Globs {
        self.uses()
            .map(|uses| uses.past.clone())
            .unwrap_or_default()
    }

    /// The words of the question `name` of `set`.
    pub(crate) fn words(
        &self,
        set: &SetName,
        name: &QuestionName,
    ) -> Option<Cow<'_, str>> {
        match set {
            set if *set == SetName::lints() => {
                self.lints.question(name.as_str()).map(Cow::Borrowed)
            }
            set if *set == SetName::kept() => {
                let check = self.kept.check(name.as_str())?;
                Some(Cow::Owned(check.words()))
            }
            _ => self.text(name).map(Cow::Borrowed),
        }
    }

    /// The words of the question `name`.
    pub(crate) fn text(&self, name: &QuestionName) -> Option<&str> {
        let of_calls = self
            .calls
            .as_ref()
            .and_then(|calls| calls.question.get(name));
        let mut of_sets = self
            .sets
            .iter()
            .flat_map(|sets| &sets.set)
            .flat_map(|set| &set.question)
            .chain(self.ways().map(|ways| &ways.question))
            .chain(self.bonds())
            .chain(self.owner_points());
        of_calls
            .or_else(|| {
                of_sets
                    .find(|question| question.name == *name)
                    .map(|question| &question.text)
            })
            .map(String::as_str)
    }

    /// How many questions a change of `lines` added and removed lines is asked at one time; none for no limit.
    pub(crate) fn at_once(&self, lines: u64) -> Option<usize> {
        let AtOnce {
            small,
            large,
            lines: from,
            review: _,
            first: _,
        } = self.sets.as_ref()?.asked_at_once;
        Some(if lines < from { small } else { large })
    }

    /// Whether anybody is asked about the ways that lead to a change.
    pub fn asks_ways(&self) -> bool {
        self.ways().or(self.traces()).is_some()
    }

    /// Whether reviewers are asked anything.
    pub(crate) fn asks_reviewers(&self) -> bool {
        self.sets.as_ref().is_some_and(|sets| {
            sets.traces.is_some()
                || sets.bonds.is_some()
                || sets.set.iter().any(QuestionSet::asks_reviewers)
        })
    }

    /// What a reviewer reads above the questions of its role.
    pub(crate) fn reviewer(&self) -> &str {
        self.sets.as_ref().map_or("", |sets| sets.reviewer.trim())
    }

    /// What a reviewer in `role` may be asked about a change in `scopes`; none where no set is there.
    pub(crate) fn of_role<'a>(
        &'a self,
        role: &RoleKey,
        scopes: &'a [InScope],
    ) -> Option<OfRole<'a>> {
        let sets = self.sets.as_ref()?;
        let mut all = Vec::new();
        // Those that a scope brings to each review: asked beside the half.
        let mut beside = 0;
        for set in sets.set.iter().filter(|set| set.asks(role)) {
            let of_set = |one: &&InScope| set.scopes.contains(&one.scope);
            let scopes: Vec<&InScope> = scopes.iter().filter(of_set).collect();
            let fits = set.any || !scopes.is_empty();
            if set.is_always() && !set.any {
                if !fits {
                    continue;
                }
                beside += set.question.len();
            }
            all.extend(set.question.iter().map(|question| RoleQuestion {
                name: &question.name,
                text: &question.text,
                fits,
                each_review: set.is_always(),
                approve: set.approve,
                scopes: scopes.clone(),
            }));
        }
        let (places, filled) = match sets.asked_at_once.review {
            None => (usize::MAX, false),
            Some(OfReview::Questions(places)) => (places, false),
            Some(OfReview::Part(Part::Half)) => {
                ((all.len() - beside).div_ceil(2) + beside, true)
            }
        };
        Some(OfRole {
            all,
            first: sets.asked_at_once.first,
            places,
            filled,
        })
    }

    /// The lines that put the change of `files` in a scope; `beside` holds the texts that [`Questions::telling`] names.
    pub(crate) fn touched(
        &self,
        files: &[ChangedFile<'_>],
        beside: &HeadFiles,
    ) -> Vec<Touched> {
        self.scopes
            .as_ref()
            .map(|scopes| scopes.scopes(files, beside))
            .unwrap_or_default()
    }

    /// The files beside a change of `paths` that tell whether one is the source of a library.
    pub(crate) fn telling<'p>(
        &self,
        paths: impl IntoIterator<Item = &'p str>,
    ) -> BTreeSet<String> {
        self.scopes
            .as_ref()
            .map(|scopes| scopes.telling(paths))
            .unwrap_or_default()
    }

    /// What the author of the change of `files`, which `touched` puts in its scopes, is asked:
    /// about each call first, then the sets that fit it.
    pub(crate) fn points(
        &self,
        files: &[ChangedFile<'_>],
        touched: &[Touched],
    ) -> Vec<AskedPoint> {
        let calls = self.calls.iter().flat_map(|settings| {
            let calls = files.iter().flat_map(|file| settings.calls(file));
            calls.map(|call| AskedPoint {
                set: SetName::calls(),
                questions: settings.asks(&call.kind).to_vec(),
                place: call.into(),
            })
        });
        let mut points: Vec<AskedPoint> = calls.collect();
        let sets = self.sets.iter().flat_map(|sets| &sets.set);
        let sets = sets.filter(|set| !set.asks_reviewers());
        for set in sets {
            let Some(place) = set.fits(touched) else {
                continue
            };
            points.push(AskedPoint {
                set: set.name.clone(),
                questions: set
                    .question
                    .iter()
                    .map(|question| question.name.clone())
                    .collect(),
                place,
            });
        }
        points
    }
}

impl QuestionSets {
    /// The file in `build` as it stands, not yet held against the others; none where the company has none.
    pub fn written(build: &Build) -> Result<Option<QuestionSets>, ConfigError> {
        build.read_if_there(QUESTIONS)
    }

    /// What whoever takes a row is asked about each point of the owner that it builds; none where the file does not read
    /// either. Each offer of a row asks for it, so it reads this file alone: the scopes hold expressions, slow to compile.
    pub(crate) fn before_code(build: &Build) -> Option<String> {
        QuestionSets::written(build).ok()??.points?.before
    }

    /// The sets of the build folder and the scopes they name, checked against each other and `calls`.
    fn of(
        build: &Build,
        calls: Option<&OutsideCalls>,
    ) -> Result<(Option<QuestionSets>, Option<Scopes>), QuestionsError> {
        let Some(sets) = QuestionSets::written(build)? else {
            return Ok((None, None));
        };
        let scopes = Scopes::of(build)?;
        sets.check(calls, scopes.as_ref())?;
        Ok((Some(sets), scopes))
    }

    /// Refuses what a set can't mean beside the others, the questions of `calls` and `scopes`.
    fn check(
        &self,
        calls: Option<&OutsideCalls>,
        scopes: Option<&Scopes>,
    ) -> Result<(), QuestionsError> {
        let of_calls = calls.iter().flat_map(|calls| &calls.question);
        let (mut names, mut texts): (HashSet<&QuestionName>, HashSet<&str>) =
            of_calls.map(|(name, text)| (name, text.trim())).unzip();
        for (set, asked) in [
            (SetName::ways(), self.ways.as_ref().map(|of| &of.question)),
            (
                SetName::traces(),
                self.traces.as_ref().map(|of| &of.question),
            ),
            (SetName::bonds(), self.bonds.as_ref().map(|of| &of.question)),
            (
                SetName::points(),
                self.points.as_ref().map(|of| &of.question),
            ),
        ] {
            if let Some(question) = asked
                && (!names.insert(&question.name) || !texts.insert(question.text.trim()))
            {
                return Err(QuestionsError::Twice {
                    set,
                    question: question.name.clone(),
                });
            }
        }
        let mut sets = HashSet::from([
            SetName::calls(),
            SetName::lints(),
            SetName::kept(),
            SetName::ways(),
            SetName::traces(),
            SetName::bonds(),
            SetName::points(),
        ]);
        for set in &self.set {
            if !sets.insert(set.name.clone()) {
                return Err(QuestionsError::SameSet(set.name.clone()));
            }
            if set.any != set.scopes.is_empty() {
                return Err(QuestionsError::When(set.name.clone()));
            }
            let held =
                |scope: &&ScopeName| scopes.is_some_and(|scopes| scopes.holds(scope));
            if let Some(scope) = set.scopes.iter().find(|scope| !held(scope)) {
                return Err(QuestionsError::NoScope {
                    set: set.name.clone(),
                    scope: scope.clone(),
                });
            }
            for question in &set.question {
                if !names.insert(&question.name) || !texts.insert(question.text.trim()) {
                    return Err(QuestionsError::Twice {
                        set: set.name.clone(),
                        question: question.name.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

impl QuestionSet {
    /// Whether it is put to reviewers, and not to the author.
    fn asks_reviewers(&self) -> bool {
        self.role.is_some() || self.is_always()
    }

    /// Whether each review that it fits is asked it.
    fn is_always(&self) -> bool {
        self.each_review || self.approve
    }

    /// Whether it is put to the reviewers in `role`.
    fn asks(&self, role: &RoleKey) -> bool {
        self.role
            .as_ref()
            .map_or(self.is_always(), |own| own == role)
    }

    /// The change as this set asks about it, by the lines of `touched` in its scopes; none where it doesn't fit.
    fn fits(&self, touched: &[Touched]) -> Option<AskedPlace> {
        let mine: Vec<&Touched> = touched
            .iter()
            .filter(|line| self.scopes.contains(&line.scope))
            .collect();
        if mine.is_empty() && !self.any {
            return None;
        }
        let scopes = self
            .scopes
            .iter()
            .filter(|scope| mine.iter().any(|line| line.scope == **scope));
        let lines: IndexSet<TouchedLine> = mine
            .iter()
            .map(|touched| TouchedLine {
                id: touched.id.clone(),
                line: touched.line,
            })
            .collect();
        Some(AskedPlace::Change {
            scopes: scopes.cloned().collect(),
            lines: lines.len(),
            touched: lines.into_iter().collect(),
        })
    }
}
