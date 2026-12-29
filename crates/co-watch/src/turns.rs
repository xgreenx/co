//! Whose index is built next: that of a merge first which waits for nothing else, then a draft whose author was refused
//! for want of it. The builds that began and the last times stand on disk, so that they outlive the daemon.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io,
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_callers::Shelf;
use co_core::{
    ChangeName,
    CompanySession,
    Refusal,
    Repo,
    Sha,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::messages::record::MergeLine;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    callersindex::{
        CallersIndexError,
        Reviewed,
        UnderReview,
    },
    openchanges::{
        Here,
        ReviewName,
    },
    state::{
        StateError,
        StateFile,
    },
    worked::WorkedIn,
};

/// The file of [`Lines`] below the daemon's folder, which the duty alone writes.
const FILE: &str = "index-turns.json";
/// The file of [`Asks`] beside it, which [`TurnServed`] alone writes.
const ASKS: &str = "index-asks.json";
/// The file of [`OrderlyEnd`] beside them.
const ORDERLY: &str = "index-orderly-end";

/// Whose build a crash of the daemon cut, the longest ago first. They go behind the others, so that a build which ends the
/// daemon each time keeps no other back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Line<T>(Vec<T>);

impl<T> Default for Line<T> {
    fn default() -> Line<T> {
        Line(Vec::new())
    }
}

impl<T: Clone + PartialEq> Line<T> {
    /// Lets go whoever is not among `waiting`.
    pub(crate) fn keep_only(&mut self, waiting: &[T]) {
        self.0.retain(|one| waiting.contains(one));
    }

    /// Has `one`, whose build was cut, stand at its end.
    pub(crate) fn cuts(&mut self, one: &T) {
        self.ends(one);
        self.0.push(one.clone());
    }

    /// Lets go `one`, whose build ended.
    pub(crate) fn ends(&mut self, one: &T) {
        self.0.retain(|other| other != one);
    }

    /// Where `one` stands in it; none, which is less than each place, where it does not.
    pub(crate) fn place(&self, one: &T) -> Option<usize> {
        self.0.iter().position(|other| other == one)
    }
}

/// The head of a request.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Head {
    /// Which request.
    #[serde(rename = "pr")]
    pub name: ReviewName,
    /// The commit.
    pub sha: Sha,
}

impl Head {
    /// That of `request`.
    pub fn of(request: &UnderReview) -> Head {
        Head {
            name: request.name.clone(),
            sha: request.head.clone(),
        }
    }
}

/// A build of ours.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnderWay {
    /// Of which repository.
    pub repo: Repo,
    /// In the turn of which head; none for that of a main branch.
    pub head: Option<Head>,
}

/// What the duty keeps of its builds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lines {
    /// The heads of ours that wait still and whose build went on as the daemon crashed: they go behind the others.
    #[serde(default)]
    pub(crate) cut: Line<Head>,
    /// The repositories whose main branch was being built as the daemon crashed: they go behind the others.
    #[serde(default)]
    pub(crate) cut_mains: Line<Repo>,
    /// The build that goes on.
    #[serde(default)]
    pub(crate) under_way: Option<UnderWay>,
    /// The build that went on as the last daemon ended, until its turn comes again: it goes on without a daemon.
    #[serde(default)]
    pub(crate) outlived: Option<UnderWay>,
    /// How long the last turn of a request that gave an index took in each repository.
    #[serde(default)]
    pub(crate) took: BTreeMap<Repo, SignedDuration>,
    /// Where members work.
    #[serde(default)]
    pub(crate) worked: WorkedIn,
    /// Since when each request of a stranger waits for a build, whatever was pushed to it meanwhile.
    #[serde(default)]
    pub(crate) strangers: BTreeMap<ReviewName, Timestamp>,
    /// The stranger's request whose build goes on and keeps its place: ours of its repository wait for the end.
    #[serde(default)]
    pub(crate) keeps_place: Option<ReviewName>,
}

impl Lines {
    /// Lets go what they keep of heads that are not among `waiting`.
    pub(crate) fn keep_only(&mut self, waiting: &[Head]) {
        self.cut.keep_only(waiting);
        self.outlived.take_if(|build| {
            let head = build.head.as_ref();
            head.is_some_and(|head| !waiting.contains(head))
        });
    }

    /// Keeps since when each of `due`, requests of strangers, waits at `now`, and lets the others go.
    pub(crate) fn note_strangers(&mut self, due: &Due, now: Timestamp) {
        if due.known {
            let waits =
                |name: &ReviewName| due.requests.iter().any(|one| one.name == *name);
            self.strangers.retain(|name, _| waits(name));
        }
        for request in &due.requests {
            self.strangers.entry(request.name.clone()).or_insert(now);
        }
    }

    /// Whether the turn of `head`, which begins, tells how long a build takes: it does not where its own went on from a daemon
    /// before, or where another of its repository did and is waited for.
    pub(crate) fn tells_time(&mut self, head: &Head) -> bool {
        let of_repo = |build: &UnderWay| build.repo == *head.name.repo();
        let tells = !self.outlived.as_ref().is_some_and(of_repo);
        self.outlived.take_if(|build| {
            of_repo(build) && build.head.as_ref().is_none_or(|own| own == head)
        });
        tells
    }
}

/// The lines, and the file that keeps them.
pub(crate) struct Turns {
    pub(crate) lines: Lines,
    file: StateFile<Lines>,
}

impl Turns {
    /// Those kept below `state` as a pass begins, with no build under way. One that stands there still went on as the daemon
    /// ended: at a crash its request goes behind the others, and at an [`OrderlyEnd`] it keeps its turn. A file that does not
    /// read costs the order alone, so new lines begin.
    pub(crate) fn of(state: &Path) -> Result<Turns, StateError> {
        let file: StateFile<Lines> =
            StateFile::open_or_set_aside(state.join(FILE), |error| {
                tracing::warn!(%error, "the order of the builds begins anew");
            })?;
        let mut lines = file.state().clone();
        let orderly = OrderlyEnd::below(state).taken();
        if let Some(build) = lines.under_way.take() {
            match &build.head {
                _ if orderly => {}
                Some(head) => lines.cut.cuts(head),
                None => lines.cut_mains.cuts(&build.repo),
            }
            lines.outlived = Some(build);
        }
        Ok(Turns { lines, file })
    }

    /// Keeps them as they are now.
    pub(crate) fn save(&mut self) -> Result<(), StateError> {
        self.file.save(&self.lines).map(drop)
    }
}

/// The mark that a daemon leaves as a signal ends it: no build of an index is why.
pub struct OrderlyEnd(PathBuf);

impl OrderlyEnd {
    /// That below `state`, the daemon's folder.
    pub fn below(state: &Path) -> OrderlyEnd {
        OrderlyEnd(state.join(ORDERLY))
    }

    /// Leaves it.
    pub fn mark(&self) -> io::Result<()> {
        fs::write(&self.0, "")
    }

    /// Whether it was left, which is asked once.
    pub fn taken(&self) -> bool {
        match fs::remove_file(&self.0) {
            Ok(()) => true,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!(path = %self.0.display(), %error, "how the last daemon ended is not known");
                }
                false
            }
        }
    }
}

/// Who waits for the index of a head.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Asker {
    /// The author, whom `gh pr ready` refused.
    #[default]
    Author,
    /// A merge that nothing else keeps back.
    Merge,
}

/// The head that somebody waits for, since it has no index, and since when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Asked {
    head: Sha,
    at: Timestamp,
    #[serde(default)]
    by: Asker,
    /// Who hears once the merge of a change goes: the sessions that asked for it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    sessions: BTreeSet<CompanySession>,
}

/// That of each request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct Asks(BTreeMap<ReviewName, Asked>);

impl Asks {
    fn file(state: &Path) -> Result<StateFile<Asks>, StateError> {
        StateFile::open_or_set_aside(state.join(ASKS), |error| {
            tracing::warn!(%error, "who was refused for want of a build is forgotten");
        })
    }

    /// When `request` is built. One that is ready passed the lints, so that its author was refused once counts no more. Nor
    /// does a merge that asked for one count while that is a draft again.
    fn turn(&self, request: &UnderReview) -> Turn {
        let pushed = Reverse(request.pushed);
        let asked = self.0.get(&request.name);
        let asked = asked.filter(|asked| asked.head == request.head);
        match (request.draft, asked) {
            (false, Some(asked)) if asked.by == Asker::Merge => Turn::Merges(asked.at),
            (false, _) => Turn::Ready(pushed),
            (true, Some(asked)) if asked.by == Asker::Author => Turn::Refused(asked.at),
            (true, _) => Turn::Rests(pushed),
        }
    }
}

/// When a head is built: the least is next.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    /// A finished request whose merge waits for its index alone, since then.
    Merges(Timestamp),
    /// A draft whose author waits for it, refused first then.
    Refused(Timestamp),
    /// A finished request, last pushed then: a question of its reader may wait for it.
    Ready(Reverse<Option<Timestamp>>),
    /// A draft that nobody asked for, last pushed then.
    Rests(Reverse<Option<Timestamp>>),
}

impl Turn {
    /// Whether somebody asked for the build and waits for it.
    fn is_asked(&self) -> bool {
        matches!(self, Turn::Merges(_) | Turn::Refused(_))
    }
}

/// The open requests whose head is to be read.
pub(crate) struct Due {
    /// Which, the next first.
    pub(crate) requests: Vec<UnderReview>,
    /// How many of them, the first ones, go before a main branch that was never read: somebody waits for each, or no version
    /// has its index. The others are only built again.
    pub(crate) first: usize,
    /// Whether these are all.
    pub(crate) known: bool,
    /// Why some are missing.
    pub(crate) read: Result<(), CallersIndexError>,
    /// Those whose merge waits for it alone.
    pub(crate) merges: BTreeSet<ReviewName>,
}

impl Due {
    /// Those whose turn it is in `round`.
    pub(crate) fn of(&self, round: Round) -> &[UnderReview] {
        match round {
            Round::First => &self.requests[..self.first],
            Round::All => &self.requests,
        }
    }
}

/// Which heads are built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Round {
    /// Those that go before a main branch that was never read.
    First,
    /// All that are due.
    All,
}

/// Tells which requests wait for the index of their head.
pub(crate) struct Waiting<'w> {
    /// The daemon's folder.
    pub(crate) state: &'w Path,
    /// Tells the open requests.
    pub(crate) reviewed: &'w dyn Reviewed,
}

impl Waiting<'_> {
    /// The request of ours in `repo` whose merge waits for the index of its head alone, the first that asked at `now`; none
    /// where the duty builds it already, or a crash of the daemon cut its build.
    pub(crate) fn merge(
        &self,
        repo: &Repo,
        now: Timestamp,
    ) -> Result<Option<UnderReview>, CallersIndexError> {
        let lines: StateFile<Lines> =
            StateFile::open_or_set_aside(self.state.join(FILE), |error| {
                tracing::warn!(%error, "the order of the builds begins anew");
            })?;
        let lines = lines.state();
        let under_way = lines.under_way.as_ref();
        let under_way = under_way.and_then(|build| build.head.as_ref());
        let due = self.ours(lines, now)?;
        Ok(due.requests.into_iter().find(|one| {
            one.name.repo() == repo
                && due.merges.contains(&one.name)
                && lines.cut.place(&Head::of(one)).is_none()
                && under_way != Some(&Head::of(one))
        }))
    }

    /// Those of ours at `now`, by what `lines` keep.
    pub(crate) fn ours(
        &self,
        lines: &Lines,
        now: Timestamp,
    ) -> Result<Due, CallersIndexError> {
        let asks = Asks::file(self.state)?;
        let mut due = self.due(true, now);
        let mut placed = Vec::new();
        for request in mem::take(&mut due.requests) {
            let turn = asks.state().turn(&request);
            if matches!(turn, Turn::Merges(_)) {
                due.merges.insert(request.name.clone());
            }
            let cut = lines.cut.place(&Head::of(&request));
            let answers = request.shelf(self.state).answers(&request.head);
            let answers = answers.unwrap_or_else(|error| {
                due.known = false;
                let read = mem::replace(&mut due.read, Ok(()));
                due.read = read.and(Err(error.into()));
                false
            });
            let again = answers && !turn.is_asked();
            placed.push(((cut, again, turn), request));
        }
        placed.sort_by(|(one, _), (other, _)| one.cmp(other));
        let is_first = placed
            .iter()
            .take_while(|((cut, again, _), _)| cut.is_none() && !again);
        due.first = is_first.count();
        due.requests = placed.into_iter().map(|(_, request)| request).collect();
        Ok(due)
    }

    /// Those of all repositories, `ours` or those of strangers, in no order.
    pub(crate) fn due(&self, ours: bool, now: Timestamp) -> Due {
        let repos = self.reviewed.repositories();
        let mut due = Due {
            requests: Vec::new(),
            first: 0,
            // Before the requests are known, none of them is let go.
            known: !repos.is_empty(),
            read: Ok(()),
            merges: BTreeSet::new(),
        };
        for repo in &repos {
            due.known &= self.reviewed.under_review(repo).is_some();
            match self.heads(repo, ours, now) {
                Ok(heads) => due.requests.extend(heads),
                Err(error) => {
                    due.known = false;
                    due.read = due.read.and(Err(error));
                }
            }
        }
        due
    }

    /// The open requests of `repo`, `ours` or those of strangers, whose head is to be read.
    fn heads(
        &self,
        repo: &Repo,
        ours: bool,
        now: Timestamp,
    ) -> Result<Vec<UnderReview>, CallersIndexError> {
        let shelf = Shelf::of(self.state, repo);
        let requests = self.reviewed.under_review(repo);
        let mut due = Vec::new();
        for request in requests.unwrap_or_default() {
            if request.ours != ours {
                continue;
            }
            let is_due = match request.shelf(self.state).note(&request.head)? {
                None => true,
                Some(note) if note.is_due(now, shelf.read_by().limits) => true,
                // It may hold code of the branch that it left.
                Some(note) if note.is_untouched_elsewhere(request.base.name()) => true,
                // What fails with its base is no reason to compile a stranger's again.
                Some(_) if !ours => false,
                // No build of its base tells more of it.
                Some(note) if note.is_untouched() => false,
                Some(note) => match note.base {
                    Some(base) => shelf.is_due(&base, None, now)?,
                    None => false,
                },
            };
            if is_due {
                due.push(request);
            }
        }
        Ok(due)
    }
}

/// How long the author of a request waits for the index of its head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// Whether its build goes on.
    pub begun: bool,
    /// How many builds end before it begins.
    pub before: usize,
    /// How long those take, by the last build of each repository; none where one of them is not known.
    pub takes: Option<SignedDuration>,
    /// How long its own takes, by the last one of its repository.
    pub own: Option<SignedDuration>,
}

impl Wait {
    /// That of `head`, by what `lines` keep and those that are `due`; none where it does not wait.
    fn of(head: &Head, lines: &Lines, due: &Due) -> Option<Wait> {
        let heads: Vec<Head> = due.requests.iter().map(Head::of).collect();
        let place = heads.iter().position(|one| one == head)?;
        let under_way = lines.under_way.as_ref();
        let goes_on = under_way.and_then(|build| build.head.as_ref());
        let begun = goes_on == Some(head);
        let ahead = heads[..place]
            .iter()
            .filter(|one| !begun && Some(*one) != goes_on);
        let repos: Vec<&Repo> = under_way
            .filter(|_| !begun)
            .map(|build| &build.repo)
            .into_iter()
            .chain(ahead.map(|one| one.name.repo()))
            .collect();
        let took = |repo: &Repo| lines.took.get(repo).copied();
        let takes = repos.iter().try_fold(SignedDuration::ZERO, |all, repo| {
            Some(all.saturating_add(took(repo)?))
        });
        // How long a stranger's takes, nobody noted.
        let stranger_s = lines.keeps_place.as_ref().filter(|name| {
            !begun && name.repo() == head.name.repo() && !due.merges.contains(&head.name)
        });
        Some(Wait {
            begun,
            before: repos.len() + usize::from(stranger_s.is_some()),
            takes: takes.filter(|_| stranger_s.is_none()),
            own: took(head.name.repo()),
        })
    }

    /// `took` in whole minutes, the begun one too.
    fn minutes(took: SignedDuration) -> String {
        match took.as_secs().max(1).unsigned_abs().div_ceil(60) {
            1 => "a minute".to_owned(),
            minutes => format!("{minutes} minutes"),
        }
    }
}

/// `3 builds stand before its own and take about 14 minutes; its own takes about 5 minutes`.
impl fmt::Display for Wait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.begun, self.before) {
            (true, _) => f.write_str("its build goes on now")?,
            (false, 0) => f.write_str("its build is next")?,
            (false, before) => {
                let (stand, take) = match before {
                    1 => ("build stands", "takes"),
                    _ => ("builds stand", "take"),
                };
                write!(f, "{before} {stand} before its own")?;
                match self.takes {
                    Some(takes) => {
                        write!(f, " and {take} about {}", Wait::minutes(takes))?;
                    }
                    None => f.write_str(", for a time that is not known yet")?,
                }
            }
        }
        match self.own {
            Some(own) => write!(f, "; its own takes about {}", Wait::minutes(own)),
            None => Ok(()),
        }
    }
}

/// `pr.turn`: the author of a request was refused since its head has no index. From then on it is built before what nobody
/// waits for. The answer tells how long that takes; none where the head waits for no build.
pub struct TurnRoute;

impl Route for TurnRoute {
    const NAME: &'static str = "pr.turn";
    type Ask = Head;
    type Answer = Option<Wait>;
}

/// `pr.merge-turn`: a merge by hand was refused since its head has no index, and for nothing else. From then on that is built
/// before all others.
pub struct MergeTurnRoute;

impl Route for MergeTurnRoute {
    const NAME: &'static str = "pr.merge-turn";
    type Ask = Head;
    type Answer = Option<Wait>;
}

/// Answers [`MergeTurnRoute`].
pub struct MergeTurnServed(pub Arc<TurnServed>);

/// Answers [`TurnRoute`].
pub struct TurnServed {
    /// The daemon's folder.
    pub state: PathBuf,
    /// Tells the open requests.
    pub reviewed: Arc<dyn Reviewed>,
    /// The repositories that stand on this computer.
    pub here: Here,
    /// Held while the file of the asks is written.
    pub writes: Mutex<()>,
}

impl TurnServed {
    /// Has the commit `sha` of `change`, whose merge `session` asked for at `now` and the lints alone keep back, built before all
    /// others, and gives how long that takes; none where it waits for no build. The ask stands until [`TurnServed::answers`]
    /// takes it out.
    pub fn change_waits(
        &self,
        (change, sha): (&ChangeName, &Sha),
        session: &CompanySession,
        now: Timestamp,
    ) -> Result<Option<Wait>, Refusal> {
        let places = self.here.places.iter();
        let open = places.filter_map(|place| self.reviewed.under_review(&place.repo));
        let name = open
            .flatten()
            .map(|one| one.name)
            .find(|name| name.change() == *change)
            .ok_or_else(|| Refusal::new(format!("{change} is not seen open yet")))?;
        let head = Head {
            name,
            sha: sha.clone(),
        };
        let by = (Asker::Merge, Some(session));
        self.waits(&head, by, now).map_err(Refusal::of)
    }

    /// [`TurnServed::merge_waits`] of the head that `line` names. Where that is not kept, its build comes in its usual turn.
    pub fn line_waits(&self, line: &MergeLine, now: Timestamp) {
        let head = line.sha.parse().map_err(Refusal::of).map(|sha| Head {
            name: line.pr.clone().into(),
            sha,
        });
        let kept =
            head.and_then(|head| self.merge_waits(&head, now).map_err(Refusal::of));
        if let Err(error) = kept {
            tracing::warn!(%error, pr = %line.pr, "co_watch::turns: its index is not built first");
        }
    }

    /// The heads of the changes whose merge somebody waits for.
    pub(crate) fn changes_asked(&self) -> Result<Vec<Head>, StateError> {
        let file = Asks::file(&self.state)?;
        let asks = file.state().0.iter();
        let of_change = asks.filter(|(name, asked)| {
            name.pull_request().is_none() && asked.by == Asker::Merge
        });
        let heads = of_change.map(|(name, asked)| Head {
            name: name.clone(),
            sha: asked.head.clone(),
        });
        Ok(heads.collect())
    }

    /// Takes the ask of a merge for `head` out; gives who asked.
    pub(crate) fn answers(
        &self,
        head: &Head,
    ) -> Result<BTreeSet<CompanySession>, StateError> {
        let writes = self.writes.lock().whole();
        let mut file = Asks::file(&self.state)?;
        let mut asks = file.state().clone();
        let of_merge = |asked: &Asked| asked.head == head.sha && asked.by == Asker::Merge;
        let mut sessions = BTreeSet::new();
        if asks.0.get(&head.name).is_some_and(of_merge)
            && let Some(asked) = asks.0.remove(&head.name)
        {
            file.save(&asks)?;
            sessions = asked.sessions;
        }
        drop(writes);
        Ok(sessions)
    }

    /// How long the build of `head` takes, for which `by` asks at `now`; none where it waits for none.
    fn waits(
        &self,
        head: &Head,
        by: (Asker, Option<&CompanySession>),
        now: Timestamp,
    ) -> Result<Option<Wait>, CallersIndexError> {
        self.keep(head, by, now)?;
        let kept: StateFile<Lines> = StateFile::open(self.state.join(FILE))?;
        let waiting = Waiting {
            state: &self.state,
            reviewed: &*self.reviewed,
        };
        let due = waiting.ours(kept.state(), now)?;
        let wait = Wait::of(head, kept.state(), &due);
        due.read?;
        Ok(wait)
    }

    /// Has `head`, whose merge waits for its index alone at `now`, built before all others.
    pub fn merge_waits(&self, head: &Head, now: Timestamp) -> Result<(), StateError> {
        self.keep(head, (Asker::Merge, None), now)
    }

    /// Keeps that `by` asked for `head` at `now`, and in which `session`, and lets go the asks of requests that are open no
    /// more. One at another head than the open request has stays: the daemon may not have read the last push yet.
    fn keep(
        &self,
        head: &Head,
        (by, session): (Asker, Option<&CompanySession>),
        now: Timestamp,
    ) -> Result<(), StateError> {
        let writes = self.writes.lock().whole();
        let mut file = Asks::file(&self.state)?;
        let mut asks = file.state().clone();
        asks.0.retain(|name, _| {
            let open = self.reviewed.under_review(name.repo());
            open.is_none_or(|open| open.iter().any(|one| one.name == *name))
        });
        let known = asks.0.get_mut(&head.name);
        match known.filter(|known| known.head == head.sha && known.by == by) {
            Some(known) => known.sessions.extend(session.cloned()),
            None => {
                let asked = Asked {
                    head: head.sha.clone(),
                    at: now,
                    by,
                    sessions: session.cloned().into_iter().collect(),
                };
                asks.0.insert(head.name.clone(), asked);
            }
        }
        let saved = file.save(&asks).map(drop);
        drop(writes);
        saved
    }
}

impl Serves for TurnServed {
    type Route = TurnRoute;
    type Error = CallersIndexError;

    fn serve(&self, head: Head) -> Result<Option<Wait>, CallersIndexError> {
        self.waits(&head, (Asker::Author, None), Timestamp::now())
    }
}

impl Serves for MergeTurnServed {
    type Route = MergeTurnRoute;
    type Error = CallersIndexError;

    fn serve(&self, head: Head) -> Result<Option<Wait>, CallersIndexError> {
        self.0.waits(&head, (Asker::Merge, None), Timestamp::now())
    }
}
