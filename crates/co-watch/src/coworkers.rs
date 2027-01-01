//! The requests of coworkers: what their authors are still owed is one ask to the team lead, and what the lead sends them is
//! posted once.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt::Write as _,
    io,
    mem,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
    time::Duration,
};

use co_core::{
    Account,
    At,
    Body,
    Build,
    Doer,
    MANAGER,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PrState,
    PullRequestRef,
    Refusal,
    ReplyBegun,
    ReplyUndone,
    Sha,
    Whole as _,
};
use co_github::{
    Act,
    Acting,
    Answers,
    Before,
    GitHub,
    KeptCarry,
    Seen,
    Spoken,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::Wake,
        room::{
            Part,
            Room,
        },
    },
    msg::notices::WatcherSends,
};
use co_store::{
    board::TellsCarried,
    called::called,
    index::Index,
    roster::{
        Absent,
        Session,
    },
    settings::Settings,
    store::{
        Store,
        Writer,
    },
    task::{
        Needs,
        NoCarry,
        Recorded,
        Task,
        Tasks as _,
        owed::{
            About,
            Kept,
            Owed,
        },
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
    event::GitHubEvent,
    hook::TaskSettles,
    prs::Hears,
    rounds::RoundEnds,
};

/// How often every request is looked at anew.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How soon a request is looked at again that was not read, or whose comment GitHub did not tell of yet.
const AGAIN: Duration = Duration::from_secs(60);

/// A comment for the coworker who opened a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// The request.
    pub url: PullRequestRef,
    /// The commit that the reviews judged.
    pub head: Sha,
    /// What it tells.
    pub items: Vec<OwedItem>,
    /// The comment.
    pub text: String,
}

impl Reply {
    fn act(begun: &ReplyBegun) -> Act {
        Act::Comment {
            pr: begun.url.clone(),
            head: begun.head.clone(),
            text: begun.text.clone(),
        }
    }
}

/// Posts what a team lead sends a coworker, once: that it begins is written down before it is posted, and from then on it is
/// looked for and never posted again by itself.
pub struct Replying {
    /// The tasks.
    pub store: Arc<Store>,
    /// Posts there, and looks for it; none where the company has no App, whose lead posts by hand and says so in the draft.
    pub acting: Option<Arc<dyn Acting + Send + Sync>>,
    /// The company's routes, as each write to a task takes them.
    pub settings: Settings,
}

impl Replying {
    /// The App, which writes each comment.
    const BY: Doer = Doer::Account(Account::App);

    /// Posts `reply` on a request that `task` links, and answers its link. Refused where one of its items has an end by now,
    /// or another comment is on its way.
    pub fn post(&self, task: &str, reply: Reply) -> Result<String, Refusal> {
        let Reply {
            url,
            head,
            items,
            text,
        } = reply;
        let Some(acting) = &self.acting else {
            return Err(Refusal::new(format!(
                "`co` posts nothing on {url}, since no App of the company does: post the comment by hand, and give its link as \
                 `posted` in the draft"
            )));
        };
        let mut begun = ReplyBegun {
            url,
            head,
            items,
            text,
            newest: None,
        };
        let act = Reply::act(&begun);
        let before = acting.before(&act, &Replying::BY, false);
        let before = before.map_err(|why| {
            Refusal::new(format!("nothing was posted on {}: {why}", begun.url))
        })?;
        begun.newest = before.newest;
        self.begins(task, &begun)?;
        let seen = acting.start(&act, &Replying::BY, &before);
        self.settles(task, &begun, seen)
    }

    /// Writes down that `begun` begins, in one step with the look whether it still may.
    fn begins(&self, task: &str, begun: &ReplyBegun) -> Result<(), Refusal> {
        let url = &begun.url;
        let set = self.settings.now();
        self.store.write(|write| {
            let now = write.load(task).map_err(Refusal::of)?;
            if now.reply_begun(url).is_some() {
                return Err(Refusal::new(format!(
                    "another comment for the author of {url} is on its way, and it is not known yet whether it is there: the lead \
                     hears of it"
                )));
            }
            if begun
                .items
                .iter()
                .any(|item| now.owed_end(url, item).is_some())
            {
                return Err(Refusal::new(format!(
                    "a part of it was sent or ended meanwhile: `co pr reply {url}` writes the draft anew"
                )));
            }
            let writer = Writer {
                session: &Session::watcher(),
                routing: &set.config.routing,
                carry: &mut NoCarry,
            };
            write
                .append(task, begun.clone().into(), writer, None)
                .map_err(Refusal::of)?;
            Ok(())
        })
    }

    /// Writes down what became of `begun`, which GitHub shows as `seen`. Refused where it is not there, or nobody can tell yet.
    fn settles(
        &self,
        task: &str,
        begun: &ReplyBegun,
        seen: Seen,
    ) -> Result<String, Refusal> {
        let url = &begun.url;
        match seen {
            Seen::Done { link, .. } => {
                let link = link.unwrap_or_else(|| url.to_string());
                let ends = begun.items.iter().map(|item| OwedEnded {
                    url: url.clone(),
                    item: item.clone(),
                    end: OwedEnd::Sent(link.clone()),
                });
                self.ends(task, ends.collect())?;
                Ok(link)
            }
            Seen::NotDone { why } => {
                let undone = ReplyUndone {
                    url: url.clone(),
                    why: why.clone(),
                };
                self.writes(task, vec![undone.into()])?;
                Err(Refusal::new(format!(
                    "the comment is not on {url}, and what it was to tell is owed as before: {why}"
                )))
            }
            Seen::Unknown { why, .. } | Seen::Waits { why, .. } => {
                Err(Refusal::new(format!(
                    "whether the comment is on {url} is not known yet: {why}. It is looked for, and nothing is sent meanwhile"
                )))
            }
            Seen::Runs { link, .. } => Err(Refusal::new(format!(
                "whether the comment is on {url} is not known yet: {link}"
            ))),
        }
    }

    /// Looks whether `begun`, which a stop or a silent GitHub left open, is there, and writes down what it finds.
    fn resumes(
        &self,
        task: &str,
        begun: &Recorded<ReplyBegun>,
    ) -> Result<String, Refusal> {
        let before = Before::comment(begun.at, begun.body.newest);
        let Some(acting) = &self.acting else {
            return Err(Refusal::new(format!(
                "whether the comment is on {} is not known: no App of the company looks for it",
                begun.body.url
            )));
        };
        let seen = acting.seen(&Reply::act(&begun.body), &before, None);
        self.settles(task, &begun.body, seen)
    }

    /// Writes `ends` into the log of `task`, all or none.
    pub fn ends(&self, task: &str, ends: Vec<OwedEnded>) -> Result<(), Refusal> {
        self.writes(task, ends.into_iter().map(Into::into).collect())
    }

    fn writes(&self, task: &str, bodies: Vec<Body>) -> Result<(), Refusal> {
        let set = self.settings.now();
        self.store.write(|write| {
            for body in &bodies {
                let writer = Writer {
                    session: &Session::watcher(),
                    routing: &set.config.routing,
                    carry: &mut NoCarry,
                };
                write
                    .append(task, body.clone(), writer, None)
                    .map_err(Refusal::of)?;
            }
            Ok(())
        })
    }
}

/// What hears that something happened to a request on GitHub.
#[derive(Clone)]
pub struct CoworkerNews {
    room: Arc<Room>,
    named: Arc<Mutex<BTreeSet<PullRequestRef>>>,
    heard: Arc<AtomicU64>,
}

impl CoworkerNews {
    /// What hears of it, and wakes who waits on `room`.
    pub fn of(room: Arc<Room>) -> CoworkerNews {
        CoworkerNews {
            room,
            named: Arc::default(),
            heard: Arc::default(),
        }
    }

    /// What wakes the duty: one of these events, or a change of the tasks, whose verdicts it reads.
    fn wakes(&self) -> Box<dyn News> {
        let heard = Arc::clone(&self.heard);
        let count = move |room: &Room, _: &Mailroom| {
            [heard.load(Ordering::SeqCst), room.moves(Part::Store)]
        };
        Box::new(CountNews::since(None, &self.room, count))
    }
}

impl Hears for CoworkerNews {
    fn hear(&self, event: &GitHubEvent) {
        if let Some(pr) = event.request() {
            self.named.lock().whole().insert(pr);
            self.heard.fetch_add(1, Ordering::SeqCst);
            self.room.wake();
        }
    }
}

/// The asks that are out, over a restart too.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CoworkersTold {
    /// The first pass: what a coworker wrote before it counts as answered by whatever the company wrote there later.
    since: Option<At>,
    /// The ask about each request.
    asked: BTreeMap<PullRequestRef, Asked>,
}

/// An ask that is out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Asked {
    lead: String,
    text: String,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    /// The last look at each request; none for one that was not read whole.
    at: HashMap<PullRequestRef, Look>,
    /// When every request is looked at anew.
    all: Option<Timestamp>,
    /// When one is looked at again: its round is over then, or it was not read.
    again: BTreeMap<PullRequestRef, Timestamp>,
}

/// A look at a request.
#[derive(Debug)]
struct Look {
    /// How many events its task had: it stands as it did until another.
    events: usize,
    /// The ask that is out since. Where another is stored, the pass that found this one was not kept.
    asked: Option<Asked>,
    /// Whether the request is over and its author is owed nothing: only what happens there, or a new finding, brings it back.
    is_done: bool,
}

impl Looked {
    /// Whether `one`, about which `asked` is out, is to be looked at `now`.
    fn is_due(&self, one: &Open, asked: Option<&Asked>, now: Timestamp) -> bool {
        let again = self.again.get(&one.pr);
        let is_time = again.is_some_and(|again| *again <= now);
        let Some(look) = self.at.get(&one.pr) else {
            return again.is_none() || is_time;
        };
        let is_moved = look.events != one.task.events.len();
        match look.is_done {
            true => is_moved && !one.task.owed(&one.pr, &[]).is_empty(),
            false => is_moved || is_time || look.asked.as_ref() != asked,
        }
    }

    /// Something happened to `pr`: it is looked at anew.
    fn forget(&mut self, pr: &PullRequestRef) {
        self.at.remove(pr);
        self.again.remove(pr);
    }

    /// `pr` was not read whole, and is looked at again at `again`.
    fn fails(&mut self, pr: PullRequestRef, again: Timestamp) {
        self.at.remove(&pr);
        self.again.insert(pr, again);
    }
}

/// A request of a coworker whose review goes on: past its merge too, until its author has read all of it.
struct Open {
    pr: PullRequestRef,
    lead: String,
    task: Arc<Task>,
    /// Whether it merged or closed.
    is_over: bool,
}

impl Open {
    /// Every one, but for those that were over before `since`.
    fn all(index: &Index, gone: &Absent, since: At) -> Vec<Open> {
        let of = |pr: &PullRequestRef, task: Arc<Task>, is_over: bool| {
            task.is_coworkers(pr).then(|| Open {
                pr: pr.clone(),
                lead: task.lead(gone).unwrap_or(MANAGER).to_owned(),
                task,
                is_over,
            })
        };
        let open = index
            .unsettled()
            .filter_map(|one| of(one.pr()?, Arc::clone(one.task), false));
        let shared = index.shared();
        let over = shared.iter().filter(|task| task.open()).flat_map(|task| {
            let settled = task.settled.iter();
            let settled = settled.filter(|(change, one)| {
                one.at >= since || task.goes_on(*change).is_some()
            });
            settled.filter_map(|(change, _)| {
                of(change.pull_request()?, Arc::clone(task), true)
            })
        });
        open.chain(over).collect()
    }

    /// The ends of those of `owed` words that something of ours among `written` answers: a line below them in their thread, or
    /// for words from before `since` whatever we wrote there later.
    fn answered(&self, owed: &[Owed], written: &[Spoken], since: At) -> Vec<OwedEnded> {
        let ours = || written.iter().filter(|one| one.note.ours());
        let ends = owed.iter().filter_map(|one| {
            let About::Word(word) = &one.about else {
                return None;
            };
            let said = word.note.since();
            let answers = |own: &&Spoken| {
                let thread = |one: &Spoken| one.at_line.as_ref().map(|line| line.thread);
                let is_below = thread(word)
                    .is_some_and(|own_thread| thread(own) == Some(own_thread));
                own.note.at > said && (is_below || said < since)
            };
            let own = ours().find(answers)?;
            Some(OwedEnded {
                url: self.pr.clone(),
                item: one.item.clone(),
                end: OwedEnd::Sent(own.note.url.clone()),
            })
        });
        ends.collect()
    }
}

/// The duty: one pass at each change of a task and each event of a request.
pub struct Coworkers<G> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// Takes an ask back.
    pub sends: WatcherSends,
    /// GitHub, which tells what people wrote.
    pub github: Arc<G>,
    /// Looks for a comment that a stop left open.
    pub replying: Arc<Replying>,
    /// The settings of the reviews.
    pub build: Build,
    /// Which earlier verdicts count at a head.
    pub carry: Arc<KeptCarry>,
    /// Which reviews each request needs now.
    pub turns: Box<TellsCarried>,
    /// Where the end of a review is recorded that outlived its request.
    pub records: Arc<dyn TaskSettles>,
    /// What happened on GitHub.
    pub news: CoworkerNews,
    /// What the passes before found.
    pub looked: Looked,
}

/// What a look at a request found.
struct Found {
    /// The ask that it calls for; none where its author is owed nothing yet.
    text: Option<String>,
    /// When to look again though nothing happens.
    again: Option<Timestamp>,
    /// Whether its author is owed nothing at all.
    is_clear: bool,
}

impl<G: GitHub> Coworkers<G> {
    /// Looks at `open`, and ends its review where it merged or closed, each review that it needs is in and its author is owed
    /// nothing. One that closed as a draft was never handed to a review. Its words count as answered by a later comment where
    /// they are from before `since`.
    fn look(
        &self,
        open: &mut Open,
        (needs, is_draft): (&dyn Needs, bool),
        (since, now): (At, Timestamp),
    ) -> Result<Found, PassError> {
        let pr = open.pr.clone();
        let id = open.task.id.clone();
        if let Some(begun) = open.task.reply_begun(&pr) {
            if let Err(why) = self.replying.resumes(&id, begun) {
                tracing::warn!(%pr, %why, "co_watch::coworkers: a comment that was begun is not settled");
            }
            open.task = Arc::new(self.replying.store.load(&id)?);
            // Until it is known whether it is there, an end or an ask may be about what it tells.
            if open.task.reply_begun(&pr).is_some() {
                return Ok(Found {
                    text: None,
                    again: Some(now + AGAIN),
                    is_clear: false,
                });
            }
        }
        let written = self.github.written(&pr)?;
        let owed = open.task.owed(&pr, &written);
        let ends = open.answered(&owed, &written, since);
        if !ends.is_empty() {
            self.replying.ends(&id, ends)?;
            open.task = Arc::new(self.replying.store.load(&id)?);
        }
        let mut owed = open.task.owed(&pr, &written);
        let is_clear = owed.is_empty() && open.task.goes_on(&pr).is_none();
        let mut again = None;
        let kept = self.carry.as_ref();
        let mut carry = kept.carry();
        let mut turns = open.task.turns(&mut carry).by(needs);
        if owed.is_empty()
            && let Some(head) = open.task.goes_on(&pr)
            && !open.task.owes(&pr)
            && (is_draft || turns.is_reviewed(&pr, head).map_err(Refusal::of)?)
        {
            self.records.reviewed(&open.task, &pr)?;
            return Ok(Found {
                text: None,
                again,
                is_clear: false,
            });
        }
        let raised = |one: &Owed| match &one.item {
            OwedItem::Finding(raised) => Some(raised.at),
            OwedItem::StillOpen { judged, .. } => Some(*judged),
            OwedItem::TakenBack(_) | OwedItem::Word { .. } => None,
        };
        let given: Vec<At> = owed.iter().filter_map(raised).collect();
        if let (Some(first), Some(last)) = (given.iter().min(), given.iter().max()) {
            let seats = turns.unanswered(&pr).map_err(Refusal::of)?;
            let over = RoundEnds {
                first: Some(*first),
                last: Some(*last),
                is_whole: seats.is_empty(),
            }
            .over(now);
            if over > now {
                again = Some(over);
                owed.retain(|one| raised(one).is_none());
            }
        }
        let text = (!owed.is_empty())
            .then(|| self.ask(open, &owed))
            .transpose()?;
        Ok(Found {
            text,
            again,
            is_clear,
        })
    }

    /// What the lead is asked about `open`, whose author is `owed` this. What stays with us is named by its role, its number and its
    /// place alone.
    fn ask(&self, open: &Open, owed: &[Owed]) -> Result<String, PassError> {
        let pr = &open.pr;
        let closed = self.build.kept_back()?;
        let (mut goes, mut back) = (0, 0);
        let (mut unsaid, mut stays, mut words) = (Vec::new(), Vec::new(), Vec::new());
        for one in owed {
            let (tags, raised, is) = match (&one.about, &one.item) {
                (About::Word(word), _) => {
                    words.push(format!("* {}, {}", word.note.author, word.note.url));
                    continue;
                }
                (About::Finding(tags), OwedItem::Finding(raised)) => (tags, raised, ""),
                (About::StillOpen(tags, _), OwedItem::StillOpen { raised, .. }) => {
                    (tags, raised, ", still open")
                }
                (About::TakenBack(tags, ..), OwedItem::TakenBack(raised)) => {
                    (tags, raised, ", no longer asked for")
                }
                (About::Finding(_) | About::StillOpen(..) | About::TakenBack(..), _) => {
                    continue;
                }
            };
            match (one.kept(&pr.repo, &closed), &one.about) {
                (Some(why), _) => {
                    let role = one.role.as_ref().map(|role| called(role.as_str()));
                    let role = role.map(|role| role.to_string()).unwrap_or_default();
                    let line =
                        format!("- {role} {}, `{}`{is}", raised.finding, tags.place);
                    match why {
                        Kept::Unsaid => unsaid.push(line),
                        // The end of the first item says how they heard of it, or why they did not.
                        Kept::Apart if matches!(one.about, About::TakenBack(..)) => {
                            stays.push(format!(
                                "{line}: {why}; where its author never heard of it, say just that in `kept`"
                            ));
                        }
                        Kept::Marked(_) | Kept::Closed(_) | Kept::Apart => {
                            stays.push(format!("{line}: {why}"));
                        }
                    }
                }
                (None, About::TakenBack(..)) => back += 1,
                (None, _) => goes += 1,
            }
        }
        let approves = match open.is_over {
            true => "The request is over: what we found is for a next change of theirs.",
            false => "We approve the request on GitHub only after that.",
        };
        let mut text = format!(
            "{}: the author of {pr}, a coworker, waits for you. Findings to read: {goes}. No longer asked for: {back}. Their words \
             without an answer: {}. `co pr reply {pr}` writes the draft. Read it for what has to stay with us and for its \
             tone, then `co pr reply {pr} --send`. {approves}\n",
            open.task.id,
            words.len()
        );
        if !words.is_empty() {
            let _ = writeln!(text, "Their words:\n{}", words.join("\n"));
        }
        if !unsaid.is_empty() {
            let _ = writeln!(
                text,
                "Nobody said whether these may go out. Each stands in the draft with its words, and goes out once you write `yes` in \
                 `stays` there; else say `kept`.\n{}",
                unsaid.join("\n")
            );
        }
        if !stays.is_empty() {
            let _ = writeln!(
                text,
                "These stay with us, and none of them stands in the draft: tell the author another way, or say why not.\n{}",
                stays.join("\n")
            );
        }
        Ok(text.trim_end().to_owned())
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Coworkers<G> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "coworkers";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = CoworkersTold;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        let Looked { all, again, .. } = &self.looked;
        all.iter().chain(again.values()).min().copied()
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(
        &mut self,
        told: &mut CoworkersTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let since = *told.since.get_or_insert_with(|| now.into());
        let set = self.replying.settings.now();
        let mut open = self
            .staff
            .read(|index, roster| Open::all(index, &roster.gone(&set.limits), since))?;
        let linked: BTreeSet<PullRequestRef> =
            open.iter().map(|one| one.pr.clone()).collect();
        self.looked.at.retain(|pr, _| linked.contains(pr));
        self.looked.again.retain(|pr, _| linked.contains(pr));
        for pr in mem::take(&mut *self.news.named.lock().whole()) {
            self.looked.forget(&pr);
        }
        if self.looked.all.is_none_or(|all| all <= now) {
            self.looked.at.retain(|_, look| look.is_done);
            self.looked.again.clear();
            self.looked.all = Some(now + EVERY);
        }
        for (pr, asked) in told
            .asked
            .extract_if(.., |pr, _| !linked.contains(pr))
            .collect::<Vec<_>>()
        {
            tracing::debug!(%pr, "co_watch::coworkers: the ask about a request that is over goes");
            self.sends.take_back(&asked.text)?;
        }
        let looked = &self.looked;
        open.retain(|one| looked.is_due(one, told.asked.get(&one.pr), now));
        if open.is_empty() {
            return Ok(Vec::new());
        }

        let prs: Vec<PullRequestRef> = open
            .iter()
            .filter(|one| !one.is_over || one.task.goes_on(&one.pr).is_some())
            .map(|one| one.pr.clone())
            .collect();
        let (heads, _) = Answers::past_limit(self.github.heads(&prs), &prs)?.apart();
        let needs = (self.turns)();
        let mut tells = Vec::new();
        for mut one in open {
            let pr = one.pr.clone();
            self.looked.again.remove(&pr);
            match heads.get(&pr).map(|head| head.state) {
                _ if one.is_over => {}
                Some(PrState::Open) => {}
                // Its log tells soon that it is over, where GitHub says so.
                Some(PrState::Merged | PrState::Closed) => {
                    let look = Look {
                        events: one.task.events.len(),
                        asked: told.asked.get(&pr).cloned(),
                        is_done: false,
                    };
                    self.looked.at.insert(pr.clone(), look);
                    self.looked.again.insert(pr, now + EVERY);
                    continue;
                }
                None => {
                    self.looked.fails(pr, now + AGAIN);
                    continue;
                }
            }
            let is_draft = heads.get(&pr).is_some_and(|head| head.draft);
            let found = match self.look(&mut one, (&*needs, is_draft), (since, now)) {
                Ok(found) => found,
                Err(error) => {
                    tracing::warn!(%error, %pr, "co_watch::coworkers: what its author is owed is not known");
                    self.looked.fails(pr, now + AGAIN);
                    continue;
                }
            };
            if let Some(again) = found.again {
                self.looked.again.insert(pr.clone(), again);
            }
            let asked = found.text.map(|text| Asked {
                lead: one.lead.clone(),
                text,
            });
            let look = Look {
                events: one.task.events.len(),
                asked: asked.clone(),
                is_done: one.is_over && found.is_clear,
            };
            self.looked.at.insert(pr.clone(), look);
            if told.asked.get(&pr) == asked.as_ref() {
                continue;
            }
            if let Some(old) = told.asked.remove(&pr) {
                self.sends.take_back(&old.text)?;
            }
            if let Some(asked) = asked {
                tells.push(Tell::owed(&asked.lead, &asked.text, Wake::Now));
                told.asked.insert(pr, asked);
            }
        }
        Ok(tells)
    }
}
