//! Whether nobody can start a row now, worked out from what it names each time it is asked.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter,
    sync::{
        Arc,
        LazyLock,
    },
};

use co_core::{
    Body,
    ChangeName,
    Finished,
    PointId,
    PrState,
    PullRequestRef,
    QuestionId,
    ReleaseRef,
    Repo,
    TaskId,
    pattern,
};
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    NOTHING,
    OrderWord,
    Plan,
    Row,
    RowState,
    WordLack,
};
use crate::{
    order::Subtask,
    raised::{
        self,
        Answer,
        TaskQuestions,
    },
    store::StoreError,
    task::{
        Of,
        Task,
    },
};

/// What stands between two names of a cell.
const BETWEEN: char = ',';
/// The page of a release on GitHub: its repository, and its tag as a browser writes it.
static RELEASE_PAGE: LazyLock<Regex> =
    pattern!(r"^https://github\.com/([\w.-]+/[\w.-]+)/releases/tag/([^\s?#]+)$");
/// A run of the machine's queue, as `co run` names it: `run 128`.
static RUN: LazyLock<Regex> = pattern!(r"(?i)^run (\d+)$");
/// What the page of a draft has in the place of a tag begins with.
const DRAFT: &str = "untagged-";

/// One thing a cell of names says a row waits for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Need {
    /// As written, without its marks.
    pub text: String,
    /// What that is.
    pub what: What,
}

/// How a question stands.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    /// Nobody ended it.
    Open,
    /// It ended so.
    Ended(Answer),
}

/// What a name in a cell stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// A row, until it is done.
    Row {
        /// The task of another plan's row; none for a row of its own plan.
        task: Option<TaskId>,
        /// The row's id.
        id: String,
    },
    /// A pull request, until it is merged.
    Request(PullRequestRef),
    /// A release, until GitHub shows it as published.
    Release(ReleaseRef),
    /// The page of a draft in this repository, whose address no release that is out has.
    Draft(Repo),
    /// A run of the machine's queue, until it is over.
    Run(u64),
    /// A question of a task, until it is answered: with `answer`, by words that begin with it, as `Q-0012 yes`.
    Question {
        /// The question.
        id: QuestionId,
        /// The answer the row waits for; none for any.
        answer: Option<String>,
    },
}

impl What {
    /// How a line tells that it has come.
    pub fn come(&self) -> &'static str {
        match self {
            What::Row { .. } => "is done",
            What::Request(_) => "is merged",
            What::Release(_) | What::Draft(_) => "is published",
            What::Run(_) => "is over",
            What::Question { .. } => "is answered",
        }
    }

    /// The release that `name` is, as `release:owner/name@tag` or as the link of its page; none for another name.
    fn release(name: &str) -> Option<What> {
        let Some(page) = RELEASE_PAGE.captures(name) else {
            return name.parse().ok().map(What::Release);
        };
        if page[2].starts_with(DRAFT) {
            return page[1].parse().ok().map(What::Draft);
        }
        let tag = percent_decode_str(&page[2]).decode_utf8().ok()?;
        let release = format!("release:{}@{tag}", &page[1]).parse();
        release.ok().map(What::Release)
    }
}

impl Need {
    /// Those `cell` lists: `Mark, T-0002 Runs`.
    pub(crate) fn listed(cell: &str) -> Vec<Need> {
        let bare = cell.trim();
        if NOTHING.contains(&bare.to_lowercase().as_str()) {
            return Vec::new();
        }
        let names = bare
            .split(BETWEEN)
            .map(|name| name.trim_matches([' ', '*', '_', '`', '<', '>']));
        names
            .filter(|name| !name.is_empty())
            .map(Need::of)
            .collect()
    }

    /// The one that `name` says: `Mark`, `T-0002 Runs` of another plan, the link of a pull request or of
    /// a release's page, or a run, `run 128`.
    pub fn of(name: &str) -> Need {
        let text = name.to_owned();
        let (first, answer) = name
            .split_once(' ')
            .map_or((name, None), |(id, rest)| (id, Some(rest.trim())));
        if let Ok(id) = first.parse() {
            let answer = answer
                .filter(|answer| !answer.is_empty())
                .map(str::to_owned);
            let what = What::Question { id, answer };
            return Need { text, what };
        }
        if let Ok(request) = name.parse() {
            let what = What::Request(request);
            return Need { text, what };
        }
        if let Some(what) = What::release(name) {
            return Need { text, what };
        }
        if let Some(run) = RUN.captures(name).and_then(|run| run[1].parse().ok()) {
            let what = What::Run(run);
            return Need { text, what };
        }
        let other = name
            .split_once(' ')
            .and_then(|(task, row)| Some((task.parse().ok()?, row.trim())));
        let (task, row) = match other {
            Some((task, row)) => (Some(task), row),
            None => (None, name),
        };
        let id = Row::id_of(row).to_owned();
        let what = What::Row { task, id };
        Need { text, what }
    }

    /// Whether it says what to wait for with no plan around it, and that can come: a row with its task, a question, a
    /// request, a release that is out or a run.
    pub fn is_whole(&self) -> bool {
        match &self.what {
            What::Row { task, id } => task.is_some() && !id.is_empty(),
            What::Draft(_) => false,
            What::Question { .. }
            | What::Request(_)
            | What::Release(_)
            | What::Run(_) => true,
        }
    }

    /// The task whose row it names; none for a row of its own plan or another thing.
    pub fn task(&self) -> Option<&TaskId> {
        match &self.what {
            What::Row { task, .. } => task.as_ref(),
            What::Request(_)
            | What::Release(_)
            | What::Draft(_)
            | What::Run(_)
            | What::Question { .. } => None,
        }
    }

    /// The row it names, by its task and its id, where a row of the task `own` names it; none for another thing.
    pub fn row<'n>(&'n self, own: &'n str) -> Option<(&'n str, &'n str)> {
        match &self.what {
            What::Row { task, id } => {
                Some((task.as_ref().map_or(own, TaskId::as_str), id))
            }
            What::Request(_)
            | What::Release(_)
            | What::Draft(_)
            | What::Run(_)
            | What::Question { .. } => None,
        }
    }
}

/// How what a row waits for stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stands {
    /// It has work left.
    Open,
    /// It is done, merged, published or begun.
    Done,
    /// It was given up or closed without a merge, so what the row waits for never came.
    Dropped,
    /// Its task closed while it had work left.
    Left,
    /// The question it waits for was taken back by its asker.
    TakenBack,
    /// The question it waits for one answer to was answered with no words kept to judge that by.
    Unjudged,
    /// No plan read here has a row of this name, and no log its end.
    Unknown,
}

impl Stands {
    /// Whether it never comes as things stand.
    pub fn never(self) -> bool {
        matches!(
            self,
            Stands::Dropped
                | Stands::Left
                | Stands::Unknown
                | Stands::TakenBack
                | Stands::Unjudged
        )
    }
}

impl From<&Finished> for Stands {
    fn from(end: &Finished) -> Stands {
        match end.dropped {
            Some(_) => Stands::Dropped,
            None => Stands::Done,
        }
    }
}

impl Stands {
    /// How the rows named `id` in `plan` stand together: open while one of them is.
    fn of(id: &str, plan: &Plan) -> Stands {
        let mut named = plan.of_id(id).peekable();
        if named.peek().is_none() {
            return Stands::Unknown;
        }
        let (mut stands, mut open) = (Stands::Dropped, false);
        for row in named {
            if row.done() {
                stands = Stands::Done;
            }
            open |= !row.ended();
        }
        if open { Stands::Open } else { stands }
    }
}

/// How the things that rows name and no plan holds stand: pull requests, releases and runs by the tasks'
/// logs.
#[derive(Clone, Debug, Default)]
pub struct Outside {
    requests: BTreeMap<PullRequestRef, Stands>,
    /// The releases that are out.
    published: BTreeSet<ReleaseRef>,
    /// The runs that are over.
    runs_over: BTreeSet<u64>,
    /// How each question of the open tasks stands; none where nobody told them, and every question then waits.
    questions: Option<BTreeMap<QuestionId, Asked>>,
}

impl Outside {
    /// What `rows` name, by the logs of `tasks`.
    pub fn of<'t>(rows: impl IntoIterator<Item = &'t Row>, tasks: &[&Task]) -> Outside {
        let named = rows
            .into_iter()
            .flat_map(|row| row.needs.iter().cloned().chain(row.held_for()));
        let named = named.filter_map(|need| match need.what {
            What::Request(request) => Some(request),
            What::Row { .. }
            | What::Release(_)
            | What::Draft(_)
            | What::Run(_)
            | What::Question { .. } => None,
        });
        let requests = named.map(|request| {
            let stands = Outside::request(&request, tasks);
            (request, stands)
        });
        Outside {
            requests: requests.collect(),
            published: tasks
                .iter()
                .flat_map(|task| &task.published)
                .cloned()
                .collect(),
            runs_over: tasks
                .iter()
                .flat_map(|task| &task.runs_over)
                .copied()
                .collect(),
            questions: None,
        }
    }

    /// It with how the questions of `told` stand, and one nobody asked unknown.
    pub fn told(mut self, told: &TaskQuestions) -> Outside {
        let asked = |raised: &raised::Raised| match (&raised.id, &raised.stands) {
            (raised::RaisedId::Question(id), raised::Stands::Open { .. }) => {
                Some((*id, Asked::Open))
            }
            (raised::RaisedId::Question(id), raised::Stands::Ended(_)) => Some((
                *id,
                Asked::Ended(told.answer(id).cloned().unwrap_or(Answer::Wordless)),
            )),
            (raised::RaisedId::Blocker(_), _) => None,
        };
        self.questions = Some(told.all().filter_map(asked).collect());
        self
    }

    /// How `question` stands for a row that waits for `answer`, or for any where none: open while nobody told the
    /// questions, dropped once another answer ended it, and unjudged where no words of the answer were kept.
    fn question(&self, question: &QuestionId, answer: Option<&str>) -> Stands {
        let Some(told) = &self.questions else {
            return Stands::Open;
        };
        match told.get(question) {
            None => Stands::Unknown,
            Some(Asked::Open) => Stands::Open,
            Some(Asked::Ended(Answer::TakenBack)) => Stands::TakenBack,
            Some(Asked::Ended(Answer::Wordless)) if answer.is_some() => Stands::Unjudged,
            Some(Asked::Ended(given))
                if answer.is_some_and(|answer| !given.says(answer)) =>
            {
                Stands::Dropped
            }
            Some(Asked::Ended(_)) => Stands::Done,
        }
    }

    /// How `request` stands by the logs of `tasks`: unknown where none links it, since nobody then hears of its merge.
    fn request(request: &PullRequestRef, tasks: &[&Task]) -> Stands {
        let mut stands = Stands::Unknown;
        for task in tasks.iter().filter(|task| task.prs.contains_key(request)) {
            stands = match task.settled.get(request).map(|settled| settled.body.state) {
                Some(PrState::Merged) => return Stands::Done,
                Some(PrState::Closed) => Stands::Dropped,
                Some(PrState::Open) | None => Stands::Open,
            };
        }
        stands
    }
}

/// What a row waits for, or waited for, and how that stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needed {
    /// What the row names.
    pub need: Need,
    /// How it stands.
    pub stands: Stands,
}

impl fmt::Display for Needed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`", self.need.text)?;
        let request = matches!(self.need.what, What::Request(_));
        let question = matches!(self.need.what, What::Question { .. });
        let draft = matches!(self.need.what, What::Draft(_));
        f.write_str(match self.stands {
            Stands::Open | Stands::Done => "",
            Stands::Dropped if request => " (closed without a merge)",
            Stands::Dropped if question => " (answered otherwise)",
            Stands::TakenBack => " (taken back)",
            Stands::Unjudged => " (answered with no words to judge it by)",
            Stands::Dropped => " (dropped)",
            Stands::Left => " (open in a closed task)",
            Stands::Unknown if request => " (linked in no task)",
            Stands::Unknown if question => " (asked in no open task)",
            Stands::Unknown if draft => " (a draft's page)",
            Stands::Unknown => " (no such row)",
        })
    }
}

/// Why nobody can start a row now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Its state says so, as written.
    State(String),
    /// These have not come.
    For(Vec<Needed>),
    /// What the word on the owner's orders behind it leaves open.
    Word {
        /// The row.
        row: Subtask,
        /// What it lacks.
        lacks: Vec<WordLack>,
    },
}

impl Wait {
    /// That of `row` of `task`, which lacks `lacks`; none where nothing of them keeps it. A row that a member has goes on past a
    /// missing word, since its work began, and rests for each difference that the owner did not agree to.
    pub fn word(task: &TaskId, row: &Row, mut lacks: Vec<WordLack>) -> Option<Wait> {
        lacks.retain(|one| row.taker().is_none() || one.is_difference());
        let row = Subtask {
            task: task.clone(),
            row: row.id().to_owned(),
        };
        (!lacks.is_empty()).then_some(Wait::Word { row, lacks })
    }

    /// Whether `co` learns by itself that it is over: each name can still come, or the words of a hold name what does.
    pub fn is_followed(&self) -> bool {
        match self {
            Wait::State(words) => !Need::named(words).is_empty(),
            Wait::For(needed) => needed.iter().all(|one| !one.stands.never()),
            Wait::Word { .. } => true,
        }
    }

    /// Whether nothing but rows of `task` is missing, each of them one of `own` by its id.
    pub fn is_for(&self, task: &TaskId, own: impl Fn(&str) -> bool) -> bool {
        let Wait::For(needed) = self else {
            return false;
        };
        needed.iter().all(|one| match &one.need.what {
            What::Row { task: of, id } => {
                of.as_ref().is_none_or(|of| of == task) && own(id)
            }
            _ => false,
        })
    }

    /// Whether the answer of somebody who was asked ends it, as far as the word on the owner's orders goes.
    pub fn is_asked(&self) -> bool {
        match self {
            Wait::Word { lacks, .. } => lacks.iter().all(WordLack::is_asked),
            Wait::State(_) | Wait::For(_) => false,
        }
    }

    /// Who ends one that `co` does [not follow](Wait::is_followed), and how, in words.
    pub(crate) fn ended_by(&self) -> &'static str {
        match self {
            Wait::State(_) => {
                "co does not see that happen, so the row's owner tells it when it has"
            }
            Wait::For(needed) if needed.iter().any(Needed::is_no_row) => {
                "the plan names a row it doesn't have, which its team lead mends"
            }
            Wait::For(_) => "that never comes now, so its team lead changes the plan",
            Wait::Word { .. } => "its team lead gives the word that it lacks",
        }
    }
}

impl Needed {
    /// Whether it is a row that no plan has.
    fn is_no_row(&self) -> bool {
        self.stands == Stands::Unknown && matches!(self.need.what, What::Row { .. })
    }
}

impl fmt::Display for Wait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Wait::State(state) => write!(f, "is {state}"),
            Wait::For(needed) => {
                let names: Vec<String> = needed.iter().map(ToString::to_string).collect();
                write!(f, "waits for {}", names.join(", "))
            }
            Wait::Word { row, lacks } => {
                let lacks: Vec<String> =
                    lacks.iter().map(|one| one.told(row).to_string()).collect();
                write!(f, "rests: {}", lacks.join("; "))
            }
        }
    }
}

impl Need {
    /// What the words of a hold name that ends without a word of anybody.
    pub(crate) fn named(words: &str) -> Vec<Need> {
        let names = words
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()));
        let mut names = names.filter(|name| !name.is_empty()).peekable();
        let needs = iter::from_fn(|| {
            let name = names.next()?;
            let run = name.eq_ignore_ascii_case("run");
            let id = names
                .next_if(|next| run && next.bytes().all(|byte| byte.is_ascii_digit()));
            Some(
                id.map_or_else(|| Need::of(name), |id| Need::of(&format!("{name} {id}"))),
            )
        });
        needs
            .filter(|need| !matches!(need.what, What::Row { .. }))
            .collect()
    }

    /// How it stands: by its own plan `own`, by the plan `others` gives of another task, and by `outside`.
    fn stands<'p>(
        &self,
        own: Option<&Plan>,
        others: &impl Fn(&TaskId) -> Option<&'p Plan>,
        outside: &Outside,
    ) -> Stands {
        match &self.what {
            What::Row { task, id } => {
                let plan = match task {
                    Some(task) => others(task),
                    None => own,
                };
                plan.map_or(Stands::Unknown, |plan| Stands::of(id, plan))
            }
            What::Request(request) => outside
                .requests
                .get(request)
                .copied()
                .unwrap_or(Stands::Unknown),
            What::Draft(_) => Stands::Unknown,
            What::Release(release) if outside.published.contains(release) => Stands::Done,
            What::Run(run) if outside.runs_over.contains(run) => Stands::Done,
            What::Release(_) | What::Run(_) => Stands::Open,
            What::Question { id, answer } => outside.question(id, answer.as_deref()),
        }
    }
}

impl Row {
    /// What the words of its hold name that ends without a word of anybody: requests, releases, runs and
    /// questions.
    pub fn held_for(&self) -> Vec<Need> {
        Need::named(self.on_hold().unwrap_or_default())
    }

    /// What it names to wait for: in its own plan `own`, in the plan `others` gives of another task, and in `outside`.
    pub fn needed<'p>(
        &self,
        own: Option<&Plan>,
        others: impl Fn(&TaskId) -> Option<&'p Plan>,
        outside: &Outside,
    ) -> Vec<Needed> {
        let mut found: Vec<Needed> = Vec::new();
        let mut add = |need: Need, stands| {
            if found.iter().all(|one| one.need.text != need.text) {
                found.push(Needed { need, stands });
            }
        };
        for need in &self.needs {
            add(need.clone(), need.stands(own, &others, outside));
        }
        found
    }

    /// Why nobody can start it now, where what it names stands as `needed` says; none for a row to start.
    pub fn held(&self, mut needed: Vec<Needed>) -> Option<Wait> {
        if let Some(state) = self.on_hold() {
            return Some(Wait::State(Row::cut(state)));
        }
        needed.retain(|one| one.stands != Stands::Done);
        (!needed.is_empty()).then_some(Wait::For(needed))
    }
}

/// The rows of the open tasks' plans as one read has them, by which each row's wait is worked out.
#[derive(Clone, Debug, Default)]
pub struct Waits {
    open: BTreeMap<String, Arc<Plan>>,
    /// The rows of each closed task that a row of an open one names.
    closed: BTreeMap<String, Arc<Plan>>,
    /// How each row stood that a task's log has ended, by the task and the row's id: a plan may have dropped its line.
    ended: BTreeMap<String, BTreeMap<String, Stands>>,
    outside: Outside,
    /// What each row of an open task waits for since its member let it go, by the task and the row's id.
    left: BTreeMap<String, BTreeMap<String, Vec<Need>>>,
    /// A point that a row of an open task would build otherwise than the owner said while no question asks him, by the task
    /// and the row's id.
    unasked: BTreeMap<String, BTreeMap<String, PointId>>,
    /// The open requests for each row of an open task, by the task and the row's id.
    linked: BTreeMap<String, BTreeMap<String, Vec<ChangeName>>>,
    /// What each row of an open task lacks of the word on the owner's orders, by the task and the row's id.
    lacks: BTreeMap<String, BTreeMap<String, Vec<WordLack>>>,
}

impl Waits {
    /// Those of `tasks`, a store's, each with the plan that `plan` reads for its id, the questions as `told` tells them, and
    /// the word on the owner's orders as `word` knows it.
    pub fn of(
        tasks: &[Arc<Task>],
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
        told: &TaskQuestions,
        word: &impl OrderWord,
    ) -> Result<Waits, StoreError> {
        Waits::with(tasks, plan, told, word, &[])
    }

    /// Those of `tasks` as [`Waits::of`] reads them, and how each of `also` stands, which no row names.
    pub fn with(
        tasks: &[Arc<Task>],
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
        told: &TaskQuestions,
        word: &impl OrderWord,
        also: &[Need],
    ) -> Result<Waits, StoreError> {
        let read = |task: &Arc<Task>| Ok((task.id.clone(), plan(&task.id)?));
        let open = tasks.iter().filter(|task| task.open()).map(read);
        let open = open.collect::<Result<BTreeMap<_, _>, StoreError>>()?;
        let needs = open
            .values()
            .flat_map(|plan| plan.every())
            .flat_map(|row| &row.needs)
            .chain(also);
        let named: BTreeSet<&str> =
            needs.filter_map(Need::task).map(TaskId::as_str).collect();
        let over = tasks
            .iter()
            .filter(|task| !task.open() && named.contains(task.id.as_str()));
        let closed = over
            .map(read)
            .collect::<Result<BTreeMap<_, _>, StoreError>>()?;
        let known = tasks
            .iter()
            .filter(|task| task.open() || closed.contains_key(&task.id));
        let ended = known
            .map(|task| (task.id.clone(), Waits::ends(task)))
            .collect();
        let every: Vec<&Task> = tasks.iter().map(|task| &**task).collect();
        let outside =
            Outside::of(open.values().flat_map(|plan| plan.every()), &every).told(told);
        let left = tasks
            .iter()
            .filter(|task| task.open())
            .map(|task| (task.id.clone(), Waits::left(task)));
        let unasked = tasks
            .iter()
            .filter(|task| task.open())
            .map(|task| (task.id.clone(), Waits::unasked(task, &outside)));
        let unasked = unasked.collect();
        let linked = tasks
            .iter()
            .filter(|task| task.open())
            .map(|task| (task.id.clone(), Waits::linked(task)));
        let states = told.differences();
        let lacks = open
            .iter()
            .map(|(task, plan)| (task.clone(), word.lacks(task, plan, states)))
            .collect();
        Ok(Waits {
            open,
            closed,
            ended,
            outside,
            left: left.collect(),
            unasked,
            linked: linked.collect(),
            lacks,
        })
    }

    /// The open requests for each row of `task`.
    fn linked(task: &Task) -> BTreeMap<String, Vec<ChangeName>> {
        let mut linked: BTreeMap<String, Vec<ChangeName>> = BTreeMap::new();
        for pr in task.awaited() {
            for row in task.rows_of(pr, Of::Work) {
                linked.entry(row.clone()).or_default().push(pr.clone());
            }
        }
        linked
    }

    /// What each row of `task` waits for by the log alone: what its last let-go names, and the owner's answer to each
    /// point that it would build otherwise than he said.
    fn left(task: &Task) -> BTreeMap<String, Vec<Need>> {
        let mut waits: BTreeMap<String, Vec<Need>> = BTreeMap::new();
        for (row, left) in &task.row_lefts {
            let needs = left.waits.iter().map(|one| Need::of(one));
            waits.entry(row.clone()).or_default().extend(needs);
        }
        for (row, asked) in task.points_asked() {
            let need = Need::of(&asked.to_string());
            waits.entry(row.to_owned()).or_default().push(need);
        }
        waits
    }

    /// Each row of `task` that would build a point otherwise than the owner said while no question asks him: none was put, or
    /// it was taken back.
    fn unasked(task: &Task, outside: &Outside) -> BTreeMap<String, PointId> {
        let unasked = task.points_changed().filter(|(_, _, asked)| {
            asked.is_none_or(|asked| outside.question(&asked, None) == Stands::TakenBack)
        });
        unasked
            .map(|(row, point, _)| (row.to_owned(), point))
            .collect()
    }

    /// How each row that `task`'s log has ended stood at its last end.
    fn ends(task: &Task) -> BTreeMap<String, Stands> {
        let ends = task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(end) => Some((end.row.clone(), Stands::from(&**end))),
            _ => None,
        });
        ends.collect()
    }

    /// The rows of the open task `task`.
    pub fn rows(&self, task: &str) -> &[Row] {
        self.plan(task).map(Plan::every).unwrap_or_default()
    }

    /// The plan of the open task `task`.
    fn plan(&self, task: &str) -> Option<&Plan> {
        self.open.get(task).map(|plan| &**plan)
    }

    /// The rows of each open task, by its id.
    pub fn tasks(&self) -> impl Iterator<Item = (&str, &[Row])> {
        self.open
            .iter()
            .map(|(task, plan)| (task.as_str(), plan.every()))
    }

    /// Why nobody can start `row` of the open task `task` now; none for a row to start.
    pub fn wait(&self, task: &str, row: &Row) -> Option<Wait> {
        row.held(self.needed(task, row))
            .or_else(|| self.rests(task, row))
            .or_else(|| self.lacks(task, row))
    }

    /// The rest of `row` until the word on the owner's orders behind it is whole.
    pub fn lacks(&self, task: &str, row: &Row) -> Option<Wait> {
        let lacks = self.lacks.get(task)?.get(row.id())?.clone();
        Wait::word(&task.parse().ok()?, row, lacks)
    }

    /// The rest of `row`, which a member has, until the owner is asked about each point that it would build otherwise than he
    /// said. A free row is taken first, and the take asks him.
    pub fn rests(&self, task: &str, row: &Row) -> Option<Wait> {
        row.taker()?;
        let point = self.unasked.get(task)?.get(row.id())?;
        Some(Wait::State(format!(
            "held until the owner is asked about {point}: `co point {task} {row} \"{point}=<answer>\"`",
            row = row.id()
        )))
    }

    /// How `row` of the open task `task` stands now.
    pub fn state<'a>(&'a self, task: &str, row: &'a Row) -> RowState<'a> {
        let linked = self.linked.get(task).and_then(|rows| rows.get(row.id()));
        RowState::of(
            row,
            self.wait(task, row),
            linked.into_iter().flatten().collect(),
        )
    }

    /// What `row` of the open task `task` names to wait for, and how each stands.
    pub fn needed(&self, task: &str, row: &Row) -> Vec<Needed> {
        let others = |other: &TaskId| self.named(other);
        let mut needed = row.needed(self.plan(task), others, &self.outside);
        let left = self.left.get(task).and_then(|rows| rows.get(row.id()));
        for need in left.into_iter().flatten() {
            if needed.iter().all(|one| one.need.text != need.text) {
                // A let-go's need stands in its log alone, where no lead takes the name out: a take-back ends it.
                let stands = match need.stands(self.plan(task), &others, &self.outside) {
                    Stands::TakenBack => Stands::Done,
                    stands => stands,
                };
                needed.push(Needed {
                    need: need.clone(),
                    stands,
                });
            }
        }
        for one in &mut needed {
            one.stands = self.by_log(task, &one.need, one.stands);
        }
        needed
    }

    /// What the words that hold `row` name, and how each stands.
    pub fn held_for(&self, row: &Row) -> Vec<Needed> {
        row.held_for()
            .into_iter()
            .map(|need| self.alone(need))
            .collect()
    }

    /// How `need` stands, which no row names: a row it names is one of the task it gives, so of no plan where it gives
    /// none.
    pub fn alone(&self, need: Need) -> Needed {
        let stands =
            need.stands(None, &|other: &TaskId| self.named(other), &self.outside);
        Needed {
            stands: self.by_log("", &need, stands),
            need,
        }
    }

    /// How `need` of the task `task` stands, where the plans say `stands`: a row left open in a closed task never ends,
    /// one whose merged work somebody looks at has come, and one no plan has any more stood last as its task's log says.
    fn by_log(&self, task: &str, need: &Need, stands: Stands) -> Stands {
        let Some((of, id)) = need.row(task) else {
            return stands;
        };
        match stands {
            Stands::Open if self.closed.contains_key(of) => Stands::Left,
            Stands::Unknown => {
                let ended = self.ended.get(of).and_then(|rows| rows.get(id));
                ended.copied().unwrap_or(Stands::Unknown)
            }
            stands => stands,
        }
    }

    /// The plan of a task that a row names.
    fn named(&self, task: &TaskId) -> Option<&Plan> {
        let closed = || self.closed.get(task.as_str()).map(|plan| &**plan);
        self.plan(task.as_str()).or_else(closed)
    }
}
