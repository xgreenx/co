//! Requests that lack their lead's verdict alone: once a pull request waits for nobody but its task's team lead, that
//! lead gets one open ask with the link, the commit and since when it waits. The ask ends with the verdict, and the
//! watcher takes it back once the request waits for somebody else, merges or closes. The manager stands in for a lead
//! that a task lacks, and for one who wrote the request.
//!
//! Changes asked for after the lead's approve are the author's to answer first: the lead is asked to decide them once
//! they have stood for [`CALM`] with no newer commit.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::slice;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{Decision, MANAGER, PrState, PullRequestRef, Refusal, Routing, Sha, ShortSha as _};
use co_github::github::{ByPr, GitHub};
use co_github::{Carry, CarryError, GitHubError, Known};
use co_messages::members::{KeptStaff, Staff as _};
use co_messages::messages::record::Wake;
use co_messages::messages::room::{Part, Room};
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_store::called::called;
use co_store::index::Index;
use co_store::raised::TaskQuestions;
use co_store::roster::Roster;
use co_store::task::Task;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};

/// How often the requests are read with no change of a task, at least: a hold ends without one.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The shortest sleep: a moment that is past stays so while the passes fail, and they never run without a rest.
const PAUSE: Duration = Duration::from_secs(60);

/// How long changes stand before their lead is asked to decide them.
pub const CALM: Duration = Duration::from_secs(30 * 60);

/// The duty: one pass at each change of a task.
pub struct LeadLast<G> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// Takes an ask back, over the log that holds the members' asks and holds.
    pub sends: WatcherSends,
    /// GitHub, which tells each request's newest commit.
    pub github: Arc<G>,
    /// The commits' parents, by which a merge of the base carries a verdict.
    pub known: Known,
    /// Whose lead's verdict the reviewers' calls ask for: this duty asks of those only the changes to decide.
    pub routing: Routing,
    /// What the passes before found.
    pub looked: Looked,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    /// What each open request waited for, and how many events its task had then: it waits for the same until another.
    waits: HashMap<PullRequestRef, (usize, Option<Wait>)>,
    /// The commits judged that GitHub has a newer one after, or whose request is open no more.
    passed: HashSet<(PullRequestRef, Sha)>,
    /// When the first of the waits that were still too young may be asked about.
    next: Option<Timestamp>,
}

/// The asks that are out, by the link of their request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeadLastTold(BTreeMap<String, Rung>);

/// An ask that is out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Rung {
    /// Whom it asks.
    lead: String,
    /// The commit it asks about.
    sha: Sha,
    /// The positions whose `changes` it asks to decide.
    decide: Vec<String>,
    /// What it says.
    text: String,
}

impl Rung {
    /// Whether it asks the same of the same lead as `other`.
    fn same(&self, other: &Rung) -> bool {
        (&self.lead, &self.sha, &self.decide) == (&other.lead, &other.sha, &other.decide)
    }
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum LeadLastError {
    /// The tasks or the roster did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// GitHub did not tell the requests.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// An ask was not taken back.
    #[error(transparent)]
    Taking(#[from] NoticeError),
}

/// What a request that waits for its lead alone waits for.
#[derive(Debug, Clone)]
struct Wait {
    sha: Sha,
    /// When it began to.
    since: Timestamp,
    /// The positions whose `changes` the lead decides; none where its verdict is missing.
    decide: Vec<String>,
    /// The findings of those `changes`, each with where it is.
    findings: Vec<String>,
    /// When its lead may be asked.
    due: Timestamp,
    /// The verdicts the others gave, each with who gave it.
    given: Vec<(Decision, String)>,
}

impl Wait {
    /// What `pr` of `task` waits for; none where not for its lead alone.
    fn of(task: &Task, pr: &PullRequestRef, carry: &mut Carry<'_>) -> Result<Option<Wait>, CarryError> {
        let mut turns = task.turns(carry);
        let Some(turn) = turns.judges(pr)? else {
            return Ok(None);
        };
        let Some(sha) = turn.sha else {
            return Ok(None);
        };
        let reviews = turns.reviews(pr, Some(&sha))?;
        let subject = pr.into();
        let mut contested = turns.ballots(&subject, Some(&sha), None)?;
        // A position may hold changes that the lead decided already beside those it has still to.
        let fresh = match reviews.get(task.judge(pr)) {
            Some(lead) if !turn.decide.is_empty() => {
                let objectors = turns.objectors(pr, Some(&sha), None)?;
                turns.fresh(pr, Some(&sha), lead, &objectors)?
            }
            _ => Default::default(),
        };
        contested.retain(|seat, _| fresh.contains(seat));
        let thread = task.thread(&subject);
        let asked = thread
            .iter()
            .filter(|entry| contested.values().any(|verdict| entry.records(verdict)));
        let since = turn.since.into();
        let by = |role: &str, name: &str| match name {
            "" => called(role).to_string(),
            name => format!("{name} ({})", called(role)),
        };
        Ok(Some(Wait {
            since,
            due: asked
                .map(|entry| Timestamp::from(entry.event.at) + CALM)
                .max()
                .unwrap_or(since),
            findings: contested
                .values()
                .flat_map(|verdict| verdict.findings.iter().filter(|finding| finding.kept()))
                .map(|finding| {
                    format!(
                        "`{}`: {}",
                        finding.place,
                        finding.text.lines().next().unwrap_or_default()
                    )
                })
                .collect(),
            decide: turn.decide,
            given: reviews
                .iter()
                .map(|(role, verdict)| (verdict.decision, by(role, &verdict.name)))
                .collect(),
            sha,
        }))
    }

    /// The ask of `lead` about `pr`.
    fn rung(&self, pr: &PullRequestRef, lead: &str) -> Rung {
        let given = |decision: Decision| {
            let by = self.given.iter().filter(|(given, _)| *given == decision);
            by.map(|(_, by)| by.as_str()).collect::<Vec<_>>().join(", ")
        };
        let (what, how) = if self.decide.is_empty() {
            ("verdict", "Give it".to_owned())
        } else {
            let positions: Vec<String> = self.decide.iter().map(|role| called(role).to_string()).collect();
            let how = format!(
                "Changes came after your approve, from {}. Decide them",
                positions.join(", ")
            );
            ("call", how)
        };
        let mut text = format!(
            "{pr} waits for your {what} alone, at `{}` since {}.\n",
            self.sha.short_sha(),
            self.since.strftime("%Y-%m-%d %H:%MZ")
        );
        for (decision, says) in [
            (Decision::Approve, "Approved by"),
            (Decision::Changes, "Changes asked by"),
        ] {
            let by = given(decision);
            if !by.is_empty() {
                text += &format!("{says}: {by}.\n");
            }
        }
        for finding in &self.findings {
            text += &format!("- {finding}\n");
        }
        text += &format!(
            "{how} with `co verdict`: that ends this ask. It ends by itself once the request waits for somebody else."
        );
        Rung {
            lead: lead.to_owned(),
            sha: self.sha.clone(),
            decide: self.decide.clone(),
            text,
        }
    }
}

/// An open request that no word holds.
struct Open {
    pr: PullRequestRef,
    /// Who judges it: its task's lead, or the manager where the task has none or the lead wrote it.
    lead: String,
    /// How many events its task has.
    events: usize,
    /// Whether its reviewers are called, its lead among them.
    called: bool,
    /// Its task, where that changed since the last look.
    task: Option<Task>,
}

impl Open {
    /// The open requests of `index`, each once, by the task it belongs to.
    fn all(
        (index, roster): (&Index, &Roster),
        questions: &TaskQuestions,
        routing: &Routing,
        looked: &Looked,
    ) -> Vec<Open> {
        let mut open = Vec::new();
        for task in index.tasks() {
            let events = task.events.len();
            for (pr, author) in task.unsettled_links() {
                let owner = index.task_of(&pr.into()).ok().flatten();
                if owner.is_none_or(|owner| owner.id != task.id) || questions.blocks(task, pr) {
                    continue;
                }
                let author = task.member_id(author);
                let same = looked.waits.get(pr).is_some_and(|(then, _)| *then == events);
                open.push(Open {
                    pr: pr.clone(),
                    lead: task
                        .standing_lead(roster)
                        .filter(|lead| *lead != author)
                        .unwrap_or(MANAGER)
                        .to_owned(),
                    events,
                    called: task.linked_at(pr).is_some_and(|at| routing.calls_reviewers(at)),
                    task: (!same).then(|| task.clone()),
                });
            }
        }
        open
    }
}

impl<G: GitHub + Send + Sync + 'static> LeadLast<G> {
    /// The ask each of `open` calls for now, and those of which that is not known.
    fn wanted(&mut self, open: Vec<Open>) -> (BTreeMap<String, (PullRequestRef, Rung)>, HashSet<String>) {
        let mut carry = Carry::new(&*self.github, self.known.clone(), Carry::monotonic());
        let mut waits = HashMap::new();
        let (mut wanted, mut unknown) = (BTreeMap::new(), HashSet::new());
        for Open {
            pr,
            lead,
            events,
            called,
            task,
        } in open
        {
            let wait = match task.map(|task| Wait::of(&task, &pr, &mut carry)) {
                None => self.looked.waits.remove(&pr).and_then(|(_, wait)| wait),
                Some(Ok(wait)) => wait,
                Some(Err(error)) => {
                    tracing::warn!(%error, %pr, "co_watch::leadlast: whose turn the request is is not known");
                    unknown.insert(pr.to_string());
                    continue;
                }
            };
            let wait = wait.filter(|wait| !called || !wait.decide.is_empty());
            if let Some(wait) = &wait {
                wanted.insert(pr.to_string(), (pr.clone(), wait.rung(&pr, &lead)));
            }
            waits.insert(pr, (events, wait));
        }
        self.looked.waits = waits;
        (wanted, unknown)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for LeadLast<G> {
    const NAME: &'static str = "lead-last";
    type Told = LeadLastTold;
    type Error = LeadLastError;

    fn every(&self, now: Timestamp) -> Duration {
        self.looked.next.map_or(EVERY, |next| {
            Duration::try_from(next.duration_since(now)).map_or(PAUSE, |left| left.clamp(PAUSE, EVERY))
        })
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(TaskNews::of(&self.sends.room))))
    }

    fn pass(&mut self, told: &mut LeadLastTold, now: Timestamp) -> Result<Vec<Tell>, LeadLastError> {
        // The log may still open, and the staff answers meanwhile: neither is read inside the other.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self.sends.room.read(|mailroom| mailroom.questions().of(&ids));
        let open = self
            .staff
            .read(|index, roster| Open::all((index, roster), &questions, &self.routing, &self.looked))?;
        let called = open.iter().filter(|open| open.called);
        let called: HashSet<String> = called.map(|open| open.pr.to_string()).collect();
        let (mut wanted, unknown) = self.wanted(open);
        let waits = self.looked.waits.values().filter_map(|(_, wait)| wait.as_ref());
        self.looked.next = waits.map(|wait| wait.due).filter(|due| *due > now).min();
        let directory = self.staff.reach()?.directory;
        wanted.retain(|_, (pr, _)| self.sends.room.held(&directory, slice::from_ref(pr)).is_empty());

        // Whom an ask is out to that still stands, or of which that is not known.
        let mut stand = told.0.clone();
        stand.retain(|url, rung| unknown.contains(url) || wanted.get(url).is_some_and(|(_, now)| now.same(rung)));
        let asked = |pr: &PullRequestRef, lead: &str| {
            let to = directory.resolve(lead).unwrap_or_default();
            let room = &self.sends.room;
            room.read(|mailroom| to.iter().any(|member| mailroom.inbox(member).asked_about(pr)))
        };
        let due = |pr: &PullRequestRef| {
            let wait = self.looked.waits.get(pr).and_then(|(_, wait)| wait.as_ref());
            wait.is_some_and(|wait| wait.due <= now)
        };
        // Where an older ask of the duty's own is out, only its end shows whether another one is.
        wanted.retain(|url, (pr, rung)| {
            !stand.contains_key(url)
                && due(pr)
                && !self.looked.passed.contains(&(pr.clone(), rung.sha.clone()))
                && (told.0.contains_key(url) || !asked(pr, &rung.lead))
        });
        let prs: Vec<PullRequestRef> = wanted.values().map(|(pr, _)| pr.clone()).collect();
        // GitHub first: without its answer the pass leaves no record, and an ask taken back by then would count as out.
        let heads = if prs.is_empty() {
            ByPr::new()
        } else {
            self.github.heads(&prs)?
        };
        for (url, rung) in told.0.iter().filter(|(url, _)| !stand.contains_key(*url)) {
            // An ask for the verdict stands as the lead's call, which that duty ends.
            if !(called.contains(url) && rung.decide.is_empty()) {
                self.sends.take_back(&rung.text)?;
            }
        }
        told.0 = stand;

        let mut tells = Vec::new();
        for (url, (pr, rung)) in wanted {
            match heads.get(&pr) {
                Some(head) if head.state == PrState::Open && head.sha == rung.sha => {
                    if !asked(&pr, &rung.lead) {
                        tells.push(Tell::owed(&rung.lead, &rung.text, Wake::Now));
                        told.0.insert(url, rung);
                    }
                }
                Some(_) => {
                    self.looked.passed.insert((pr, rung.sha));
                }
                None => {}
            }
        }
        Ok(tells)
    }
}

/// What wakes the duty: a change of the tasks or the staff's folder.
pub(crate) struct TaskNews {
    room: Arc<Room>,
    /// How many changes the last look followed.
    seen: Option<u64>,
}

impl TaskNews {
    /// The changes `room` counts, from the first look on.
    pub(crate) fn of(room: &Arc<Room>) -> TaskNews {
        TaskNews {
            room: Arc::clone(room),
            seen: None,
        }
    }
}

impl News for TaskNews {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let moves = self.room.wait(Instant::now() + EVERY, |_| {
                let moves = self.room.moves(Part::Store);
                (self.seen != Some(moves)).then_some(moves)
            });
            if moves.is_some() {
                self.seen = moves;
                return Ok(());
            }
        }
    }
}
