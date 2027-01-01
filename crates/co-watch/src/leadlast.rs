//! Requests that lack their lead's verdict alone: once a pull request waits for nobody but its task's team lead, that
//! lead gets one open ask with the link, the commit and since when it waits. The ask ends with the verdict, and the
//! watcher takes it back once the request waits for somebody else, merges or closes. The manager stands in for a lead
//! that a task lacks, and for one who wrote the request.
//!
//! Changes asked for after the lead's approve are the author's to answer first: the lead is asked to decide them once
//! they have stood for [`CALM`] with no newer commit.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Decision,
    MANAGER,
    PrState,
    PullRequestRef,
    Routing,
    Sha,
    ShortSha as _,
    Verdict,
};
use co_github::{
    Answers,
    Carry,
    CarryError,
    KeptCarry,
    Unread,
    github::{
        ByPr,
        GitHub,
    },
};
use co_messages::{
    members::{
        KeptStaff,
        Staff as _,
    },
    messages::record::Wake,
    msg::{
        acted::AskedAct,
        notices::WatcherSends,
    },
};
use co_store::{
    board::TellsCarried,
    called::called,
    index::Index,
    raised::TaskQuestions,
    roster::Absent,
    settings::Settings,
    task::{
        Needed,
        Needs,
        Task,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    News,
    PassError,
    STORE_REST,
    Tell,
    news::CountNews,
};

/// How often the requests are read at least, though nothing tells of a change: a hold ends so.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The shortest sleep: a moment that is past stays so while the passes fail, and they never run without a rest.
const PAUSE: Duration = Duration::from_secs(60);
/// How soon a request that GitHub did not tell of is asked about again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// How long changes stand before their lead is asked to decide them.
pub const CALM: Duration = Duration::from_secs(30 * 60);

/// The duty: one pass at each change of a task and each look at the open requests.
pub struct LeadLast<G> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// Takes an ask back, over the log that holds the members' asks and holds.
    pub sends: WatcherSends,
    /// GitHub, which tells each request's newest commit.
    pub github: Arc<G>,
    /// Which earlier verdicts count at a head, kept by the events that come.
    pub carry: Arc<KeptCarry>,
    /// Which reviews each request needs now.
    pub turns: Box<TellsCarried>,
    /// Whose lead's verdict the reviewers' calls ask for: this duty asks of those only the changes to decide.
    pub settings: Settings,
    /// What the passes before found.
    pub looked: Looked,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    /// What each open request waited for, with how many events its task had then and the reviews that it needed: it waits for
    /// the same until one of these changes.
    waits: HashMap<PullRequestRef, ((usize, Needed), Option<Wait>)>,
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
    fn of(
        task: &Task,
        pr: &PullRequestRef,
        (carry, needs): (&mut Carry<'_>, &dyn Needs),
    ) -> Result<Option<Wait>, CarryError> {
        let mut turns = task.turns(carry).by(needs);
        let Some(turn) = turns.judges(pr)? else {
            return Ok(None);
        };
        let Some(sha) = turn.sha else {
            return Ok(None);
        };
        let reviews = turns.reviews(pr, Some(&sha))?;
        let subject = pr.into();
        let ballots = turns.ballots(&subject, Some(&sha), None)?;
        // A position may hold changes that the lead decided already beside those it has still to.
        let fresh = match reviews.get(task.judge(pr)) {
            Some(lead) if !turn.decide.is_empty() => {
                let objectors = turns.objectors(pr, Some(&sha), None)?;
                turns.fresh(pr, Some(&sha), lead, &objectors)?
            }
            _ => Default::default(),
        };
        let contested: Vec<&Verdict> = ballots
            .reviews()
            .filter(|(seat, _)| fresh.contains(seat))
            .map(|(_, verdict)| verdict)
            .collect();
        let thread = task.thread(&subject);
        let asked = thread
            .iter()
            .filter(|entry| contested.iter().any(|verdict| entry.records(verdict)));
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
                .iter()
                .flat_map(|verdict| &verdict.findings)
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
            let positions: Vec<String> = self
                .decide
                .iter()
                .map(|role| called(role).to_string())
                .collect();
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

/// An open request that no word keeps from its reviews.
struct Open {
    pr: PullRequestRef,
    /// Who judges it: its task's lead, or the manager where the task has none or the lead wrote it.
    lead: String,
    /// How many events its task has, and the reviews that it needs.
    stands: (usize, Needed),
    /// Whether its reviewers are called, its lead among them.
    called: bool,
    /// Whether it merged or closed and its review goes on: a coworker's.
    goes_on: bool,
    /// Its task, where that changed since the last look.
    task: Option<Arc<Task>>,
}

impl Open {
    /// The requests of `index` that reviewers are called to, each once, by the task it belongs to.
    fn all(
        (index, gone): (&Index, &Absent),
        questions: &TaskQuestions,
        (routing, now): (&Routing, Timestamp),
        (looked, needs): (&Looked, &dyn Needs),
    ) -> Vec<Open> {
        let mut open = Vec::new();
        for one in index.to_review().filter(|one| !one.is_blocked(questions)) {
            let Some(pr) = one.pr() else { continue };
            let task = one.task;
            let stands = (task.events.len(), task.needed_now(pr, needs));
            let same = looked
                .waits
                .get(pr)
                .is_some_and(|(then, _)| *then == stands);
            open.push(Open {
                pr: pr.clone(),
                lead: task
                    .lead(gone)
                    .filter(|lead| *lead != one.author)
                    .unwrap_or(MANAGER)
                    .to_owned(),
                stands,
                called: task.calls_reviewers(pr, routing, now),
                goes_on: task.goes_on(pr).is_some(),
                task: (!same).then(|| Arc::clone(task)),
            });
        }
        open
    }
}

impl<G: GitHub + Send + Sync + 'static> LeadLast<G> {
    /// The ask each of `open` calls for now, and those of which that is not known.
    fn wanted(
        &mut self,
        open: Vec<Open>,
        needs: &dyn Needs,
    ) -> (BTreeMap<String, (PullRequestRef, Rung)>, HashSet<String>) {
        let reads = Arc::clone(&self.carry);
        let mut carry = reads.carry();
        let moved = open.iter().filter(|one| one.task.is_some());
        carry.expect(&moved.map(|one| &one.pr).collect::<Vec<_>>());
        let mut waits = HashMap::new();
        let (mut wanted, mut unknown) = (BTreeMap::new(), HashSet::new());
        for Open {
            pr,
            lead,
            stands,
            called,
            goes_on: _,
            task,
        } in open
        {
            let wait = match task.map(|task| Wait::of(&task, &pr, (&mut carry, needs))) {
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
            waits.insert(pr, (stands, wait));
        }
        self.looked.waits = waits;
        (wanted, unknown)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for LeadLast<G> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "lead-last";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    const PAUSE: Duration = PAUSE;
    type Told = LeadLastTold;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.looked.next
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(CountNews::of_the_reviews(&self.sends.room)))
    }

    fn pass(
        &mut self,
        told: &mut LeadLastTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        // The log may still open, and the staff answers meanwhile: neither is read inside the other.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self
            .sends
            .room
            .read(|mailroom| mailroom.questions().of(&ids));
        let set = self.settings.now();
        let now_told = (self.turns)();
        let open = self.staff.read(|index, roster| {
            Open::all(
                (index, &roster.gone(&set.limits)),
                &questions,
                (&set.config.routing, now),
                (&self.looked, &*now_told),
            )
        })?;
        let goes_on = open.iter().filter(|one| one.goes_on);
        let goes_on: BTreeSet<PullRequestRef> =
            goes_on.map(|one| one.pr.clone()).collect();
        let (mut wanted, unknown) = self.wanted(open, &*now_told);
        let waits = self
            .looked
            .waits
            .values()
            .filter_map(|(_, wait)| wait.as_ref());
        self.looked.next = waits.map(|wait| wait.due).filter(|due| *due > now).min();
        let directory = self.staff.reach()?.directory;
        wanted.retain(|_, (pr, _)| {
            let room = &self.sends.room;
            room.read(|mailroom| mailroom.review_hold(pr).is_none())
        });

        // Whom an ask is out to that still stands, or of which that is not known.
        let mut stand = told.0.clone();
        stand.retain(|url, rung| {
            unknown.contains(url)
                || wanted.get(url).is_some_and(|(_, now)| now.same(rung))
        });
        let asked = |pr: &PullRequestRef, lead: &str| {
            let to = directory.resolve(lead).unwrap_or_default();
            let room = &self.sends.room;
            room.read(|mailroom| {
                to.iter()
                    .any(|member| mailroom.inbox(member).asked_about(pr))
            })
        };
        let due = |pr: &PullRequestRef| {
            let wait = self
                .looked
                .waits
                .get(pr)
                .and_then(|(_, wait)| wait.as_ref());
            wait.is_some_and(|wait| wait.due <= now)
        };
        // Where an older ask of the duty's own is out, only its end shows whether another one is.
        wanted.retain(|url, (pr, rung)| {
            !stand.contains_key(url)
                && due(pr)
                && !self.looked.passed.contains(&(pr.clone(), rung.sha.clone()))
                && (told.0.contains_key(url) || !asked(pr, &rung.lead))
        });
        let prs: Vec<PullRequestRef> =
            wanted.values().map(|(pr, _)| pr.clone()).collect();
        // GitHub first: without its answer the pass leaves no record, and an ask taken back by then would count as out.
        let (heads, unread) = if prs.is_empty() {
            (ByPr::new(), Unread::default())
        } else {
            Answers::past_limit(self.github.heads(&prs), &prs)?.apart()
        };
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::leadlast: their leads are asked once they are read");
            let again = now + AGAIN;
            self.looked.next =
                Some(self.looked.next.map_or(again, |next| next.min(again)));
        }
        // What was told of one that was not read stands until it is.
        for url in unread.prs().map(ToString::to_string) {
            if let Some(rung) = told.0.get(&url) {
                stand.insert(url, rung.clone());
            }
        }
        for (_, rung) in told.0.iter().filter(|(url, _)| !stand.contains_key(*url)) {
            self.sends.take_back(&rung.text)?;
        }
        told.0 = stand;

        let mut tells = Vec::new();
        for (url, (pr, rung)) in wanted {
            match heads.get(&pr) {
                Some(head)
                    if head.sha == rung.sha
                        && (head.state == PrState::Open || goes_on.contains(&pr)) =>
                {
                    if !asked(&pr, &rung.lead) {
                        let verdict = [AskedAct::Verdict(pr.clone().into())];
                        let ask = Tell::owed(&rung.lead, &rung.text, Wake::Now);
                        tells.push(ask.answered_by(&verdict));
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
