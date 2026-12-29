//! `co verdict`: a session's verdict in its role on a pull request, a release, a push or the route.

use std::{
    collections::BTreeMap,
    env,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::{
    At,
    Body,
    ChangeName,
    Decision,
    GitDir,
    NamesChange as _,
    PullRequestRef,
    Refusal,
    Repo,
    RoleKey,
    Sha,
    ShortSha,
    Subject,
    TEAM_LEAD,
    TaskId,
    company::{
        OWNER,
        places,
    },
    daemon::ask,
};
use co_github::{
    GitHub,
    Lent,
    Source,
};
use co_lints::Linted;
use co_messages::{
    envelope::{
        Kind,
        MessageId,
        Received,
        Sender,
        ShowRoute,
    },
    queue::{
        QueueCheck,
        Stop,
    },
};
use co_review::{
    answers::{
        AskedAt,
        Callers,
        NoCallers,
        Ring,
    },
    change::{
        AtHand,
        Checkout,
    },
    company::{
        Company,
        CompanyError,
    },
    diff::{
        Change,
        DiffAsk,
        Whole,
    },
    early::{
        Early,
        EarlyAsk,
        EarlyDoes,
        EarlyRoute,
    },
    findings::Findings,
    finish::MetAnswer,
    handed::Others,
    live::{
        Live,
        ReadFirst,
        Reads,
    },
    round::HasSeat,
    verdict::{
        Judgment,
        Word,
    },
};
use co_store::{
    called::called,
    roster::{
        Absent,
        Roster,
    },
    store::Store,
    task::{
        Carries,
        CarryError,
        Task,
        Tasks as _,
        Who,
    },
};
use co_watch::{
    calls::{
        CallsRoute,
        ReadingRoute,
    },
    lints::LintAsk,
};

use super::{
    Asked,
    Keys,
    Post,
    Recorded,
};
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        callers::InClone,
        doers::FetchesAs as _,
        msg::{
            ANSWER,
            BodyFile,
            Print,
        },
        settings::kept::KeptChecks,
    },
};

/// Record this session's role verdict, which answers the PR author's open ask for that review.
#[derive(Debug, Args)]
pub struct VerdictArgs {
    /// The task.
    pub id: TaskId,
    /// PR link, `release:<owner/repo>@<tag>`, `push:<owner/repo>@<branch>`, or `route`.
    pub subject: Subject,
    /// approve or changes; none with --findings, which holds it. With neither, a pull request's reviewer reads the
    /// questions of its role, and no verdict is recorded.
    pub decision: Option<Decision>,
    /// The judged commit, full 40 characters.
    #[arg(long)]
    pub sha: Option<Sha>,
    /// Comma-separated checks that passed.
    #[arg(long, default_value = "")]
    pub checks: Keys,
    /// Why a file of the pull request is critical, with an approve that lacks the check its merge asks of your role: the
    /// task's team lead gets the sentence, and the merge stays the owner's.
    #[arg(long, value_name = "WHY")]
    pub critical: Option<String>,
    /// The verdict's note.
    #[arg(long, default_value = "")]
    pub note: String,
    /// The verdict's thread message as Markdown, written with it; - reads standard input.
    #[arg(long)]
    pub body_file: Option<BodyFile>,
    /// A review as typed fields, a JSON file: its decision, findings, components and judgement of the earlier findings
    /// that are open yet, at the live head. A fault of the change is a finding with its `severity`: `high`, `medium` or
    /// `low`. An approve leaves only those of `low` open, and they become a row of the task at the merge.
    #[arg(long)]
    pub findings: Option<PathBuf>,
    /// With --findings reading `since`: a clone of the PR's repository holding the head of your own last verdict, where co
    /// measures the change since; default: the current directory, where it is one.
    #[arg(long)]
    pub clone: Option<PathBuf>,
    /// Manager only: the position of a subagent it ran.
    #[arg(long = "for")]
    pub on_behalf: Option<String>,
    /// With --for: the subagent's name, shown in the thread entry.
    #[arg(long, default_value = "")]
    pub name: String,
    /// What you say of each thing that your reviews missed, by the numbers that `co` printed after your last verdict:
    /// `1=N-0001` for a note you wrote on it, `1=fault <what is broken or missing>` for the list of gripes, or
    /// `1=once <why it was a single case>`.
    #[arg(long = "met", value_name = "number=note|fault what|once why")]
    pub met: Vec<MetAnswer>,
}

impl Command for VerdictArgs {
    /// A `changes` stops the work it judges; an approve, a route agreement and a release or push verdict step forward.
    fn queue(&self) -> QueueCheck {
        let typed = || {
            let findings = Findings::load(self.findings.as_deref()?).ok()?;
            Some(findings.decision())
        };
        match self.decision.or_else(typed) {
            Some(Decision::Changes) => QueueCheck::Stop(Stop::Changes),
            Some(Decision::Approve) | None => QueueCheck::Forward,
        }
    }

    /// Its pull request; a verdict on a release, a push or a route waits on each unread message.
    fn about(&self) -> Option<About> {
        match &self.subject {
            Subject::PullRequest(pr) => Some(About::requests([pr])),
            Subject::Change(_)
            | Subject::Release(_)
            | Subject::Push(_)
            | Subject::Route => None,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let reads = VerdictReads {
            github: &github,
            carry: Box::new(place.carry()?.map(Lent::lenient)),
            source: Source::github(place.build().fetches_as()),
        };
        self.record(place, place.store(&checked)?, reads, &mut *ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// What a verdict reads on GitHub.
pub struct VerdictReads<'g, G> {
    /// Answers for the PR's live head.
    pub github: &'g G,
    /// Tells which earlier verdicts a merge of the PR's base carried; none where the store is a copy.
    pub carry: Box<dyn Carries<Error = CarryError> + 'g>,
    /// Where the commits come from that the reviewer's clone lacks.
    pub source: Source,
}

impl VerdictArgs {
    /// The clone the review is measured in, with the head and the base of `pr` as `live` has them: the one named, else the
    /// current directory where that is a clone of the repository.
    fn at_hand(
        &self,
        (github, source): (&impl GitHub, &Source),
        pr: &PullRequestRef,
        live: Option<&Live>,
    ) -> Option<AtHand> {
        let named = self.clone.clone().or_else(|| {
            let here = env::current_dir().ok()?;
            (GitDir::of(&here)?.github_origin().as_ref() == Some(&pr.repo))
                .then_some(here)
        })?;
        let commits: Vec<&Sha> = live.map(Live::commits).unwrap_or_default();
        let at_hand = AtHand::of(Checkout::at(named), source, &pr.repo, &commits);
        let into = live.and_then(|live| Some((live.base.as_deref()?, live.base_sha())));
        Some(match into {
            Some(into) => at_hand.marked_for(github, &pr.repo, into),
            None => at_hand,
        })
    }

    /// The clone that a change without a pull request is read in: the one named, else the current directory.
    fn here(&self) -> Result<Checkout, Refusal> {
        let here = match &self.clone {
            Some(clone) => clone.clone(),
            None => env::current_dir()
                .map_err(|e| Refusal::new(format!("no working folder: {e}")))?,
        };
        Ok(Checkout::at(here))
    }

    /// What the reviewer of `pr` has to read before its verdict counts, as `first` names it.
    fn unread(
        &self,
        first: &ReadFirst,
        co: &Company<'_>,
        github: &impl GitHub,
        (pr, clone): (&PullRequestRef, &Checkout),
    ) -> Result<String, Refusal> {
        let pull = github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
        let clone = &clone.clone().marked_for(
            github,
            &pr.repo,
            (&pull.base, pull.base_sha.as_ref()),
        );
        Ok(match &first.since {
            Some(since) => clone.since(since, &pull)?,
            None => {
                let change = Change::try_from(&pull)?;
                co.diff(&DiffAsk {
                    change: &change,
                    clone,
                    whole: &Whole::of(&change, clone)?,
                    since: false,
                    on_behalf: self.on_behalf.as_deref(),
                })?
            }
        })
    }

    /// The questions of this session's role about `pr` at its head, before a verdict on it; none where the settings hold
    /// none for a reviewer.
    fn before(
        &self,
        place: &crate::Company<'_>,
        store: &Store,
        (github, source): (&impl GitHub, &Source),
        pr: &PullRequestRef,
    ) -> Result<Option<String>, Refusal> {
        let read = github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
        let co = place.acting(store)?;
        if read.unready()
            && let Some(refused) =
                co.too_early(self.id.as_str(), pr, self.on_behalf.as_deref())?
        {
            return Err(refused);
        }
        let head = read.head_sha.clone();
        if let Some(sha) = self.sha.as_ref().filter(|sha| **sha != head) {
            return Err(Refusal::new(format!("{pr} is at {head}, not at {sha}.")));
        }
        let commits: Vec<&Sha> = [&head].into_iter().chain(&read.base_sha).collect();
        let clone = env::current_dir()
            .ok()
            .map(|here| AtHand::of(Checkout::at(here), source, &pr.repo, &commits));
        let followed = InClone::now(place).zip(clone.as_ref());
        let followed = followed.map(|(one, clone)| one.over(clone.checkout(), &read));
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |one| one);
        let at = AskedAt {
            task_id: self.id.as_str(),
            pr,
            sha: &head,
            callers,
            linted: None,
        };
        let asked = co.ask_reviewer(github, at, self.on_behalf.as_deref())?;
        // The questions stand without the words of before.
        let early = self.early(place, pr, EarlyDoes::Read);
        let early = early.inspect_err(|error| {
            tracing::warn!(%error, %pr, "co_cli::cmd::company::verdict: the words written on the draft did not read");
        });
        let asked = match early.ok().flatten() {
            Some(early) => Some(format!("{}{early}", asked.unwrap_or_default())),
            None => asked,
        };
        let word = match co.reviewer(pr, self.on_behalf.as_deref()) {
            Ok(reviewer) => co.word_asked(&reviewer.task, pr, reviewer.role.as_str())?,
            // The verdict itself says why.
            Err(CompanyError::Refused(_)) => None,
            Err(other) => return Err(other.into()),
        };
        let asked = match word {
            Some(word) => Some(format!("{}{word}\n", asked.unwrap_or_default())),
            None => asked,
        };
        Ok(asked.map(|asked| match KeptChecks::told(place, pr) {
            Some(found) => format!("{asked}{found}\n"),
            None => asked,
        }))
    }

    /// Asks the daemon for what this session wrote on `pr` while it was a draft, and `does` that with it.
    fn early(
        &self,
        place: &crate::Company<'_>,
        pr: &PullRequestRef,
        does: EarlyDoes,
    ) -> Result<Option<Early>, Refusal> {
        let asked = EarlyAsk {
            pr: pr.clone(),
            on_behalf: self.on_behalf.clone(),
            does,
        };
        Ok(ask::<EarlyRoute>(place.daemon()?, &asked, ANSWER)?)
    }

    /// What the task's team lead hears of `pr` where `--critical` says why the company does not merge it. Refuses an approve
    /// at the head that lacks a check which the merge asks of the reviewer's role and says neither, and `--critical` where
    /// nothing asks for one.
    fn critical(
        &self,
        co: &Company<'_>,
        pr: &PullRequestRef,
        live: Option<&Live>,
        approves: bool,
    ) -> Result<Option<String>, Refusal> {
        let head = live
            .zip(self.sha.as_ref())
            .and_then(|(live, sha)| live.at(sha));
        let role = match co.reviewer(pr, self.on_behalf.as_deref()) {
            Ok(reviewer) => Some(reviewer.role),
            // The verdict itself says why.
            Err(CompanyError::Refused(_)) => None,
            Err(other) => return Err(other.into()),
        };
        let mut unsaid: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        if approves && let Some((head, role)) = head.zip(role) {
            for path in &head.files {
                for (asked, check) in co.config.approvals.merge.asks(&pr.repo, path) {
                    let paths = unsaid.entry(check).or_default();
                    if role.as_str() == asked && !paths.contains(&path.as_str()) {
                        paths.push(path);
                    }
                }
            }
        }
        unsaid.retain(|check, paths| {
            !paths.is_empty() && !self.checks.0.iter().any(|said| said == check)
        });
        let asked: Vec<String> = unsaid
            .iter()
            .map(|(check, paths)| format!("`{check}`: {}", paths.join(", ")))
            .collect();
        let asked = asked.join("; ");
        match &self.critical {
            None if unsaid.is_empty() => Ok(None),
            None => {
                let lacks: Vec<&str> = unsaid.into_keys().collect();
                let checks: Vec<&str> = self
                    .checks
                    .0
                    .iter()
                    .map(String::as_str)
                    .chain(lacks)
                    .collect();
                Err(Refusal::new(format!(
                    "no verdict is recorded: the merge asks your approve for a check that it lacks. {asked}. Give \
                     the same verdict again with one of the two:\n- `--checks {}` where the company may merge it\n- `--critical \
                     \"<why, in a sentence>\"` where it may not: the team lead gets the sentence",
                    checks.join(",")
                )))
            }
            Some(_) if unsaid.is_empty() => Err(Refusal::new(
                "--critical goes with an approve at the head that lacks a check which the merge asks of your role: this \
                 one lacks none",
            )),
            Some(why) if why.trim().is_empty() => {
                Err(Refusal::new("--critical says why, in a sentence"))
            }
            Some(why) => Ok(Some(format!(
                "{pr} is approved and critical, so {OWNER} merges it: {}\nLeft out, {asked}",
                why.trim()
            ))),
        }
    }

    /// Refuses the verdict on `pr`, a draft, unless it is its author's, and keeps what `words` say until its reviewer
    /// gives one.
    fn wait(
        &self,
        place: &crate::Company<'_>,
        co: &Company<'_>,
        pr: &PullRequestRef,
        words: Early,
    ) -> Result<(), Refusal> {
        let Some(refused) =
            co.too_early(self.id.as_str(), pr, self.on_behalf.as_deref())?
        else {
            return Ok(());
        };
        if !words.speaks() {
            return Err(refused);
        }
        if let Err(error) = self.early(place, pr, EarlyDoes::Keep(words)) {
            return Err(Refusal::new(format!(
                "{refused} Your words are not kept: {error}"
            )));
        }
        Err(Refusal::new(format!(
            "{refused} Your words are kept: `co verdict {} {pr}` prints them once it is ready.",
            self.id
        )))
    }

    /// What the lints say of the change at the live head, for an approve of a member's request; none where nobody is asked
    /// about it, or nobody tells: the log says why.
    fn linted(
        &self,
        place: &crate::Company<'_>,
        task: &Task,
        (pr, live): (&PullRequestRef, Option<&Live>),
        approves: bool,
    ) -> Option<Linted> {
        if !approves || !task.prs.contains_key(pr) || task.outside.contains_key(pr) {
            return None;
        }
        let head = self.sha.clone()?;
        let base = live?.at(&head)?.base_sha.clone()?;
        let linted = place.lint_rules().and_then(|rules| match rules.ask() {
            true => {
                let repo = pr.repo.clone();
                let pr = Some(pr.clone());
                place
                    .linted_at(&LintAsk {
                        repo,
                        base,
                        head,
                        pr,
                    })
                    .map(Some)
            }
            false => Ok(None),
        });
        linted.unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "co_cli::cmd::company::verdict: the lints did not look at the change");
            None
        })
    }

    /// Since when this session has the review of the change judged. A daemon that does not tell holds no verdict up.
    fn taken(&self, place: &crate::Company<'_>) -> Option<At> {
        let change = self.subject.change()?;
        if self.on_behalf.is_some() {
            return None;
        }
        let told = place
            .daemon()
            .and_then(|daemon| Ok(ask::<ReadingRoute>(daemon, &change, ANSWER)?));
        told.unwrap_or_else(|error| {
            tracing::warn!(%error, %change, "co_cli::cmd::company::verdict: since when it was read is not known");
            None
        })
    }

    /// Who has a seat of the change judged, where this session has none, as `taken` says. A daemon that does not tell holds
    /// no verdict up.
    fn reading(&self, place: &crate::Company<'_>, taken: Option<At>) -> Vec<HasSeat> {
        let Some(change) = self.subject.change().filter(|_| taken.is_none()) else {
            return Vec::new();
        };
        let told = place
            .daemon()
            .and_then(|daemon| Ok(ask::<CallsRoute>(daemon, &change, ANSWER)?));
        let seats = told.unwrap_or_else(|error| {
            tracing::warn!(%error, %change, "co_cli::cmd::company::verdict: who reads it is not known");
            Vec::new()
        });
        let reads = seats.into_iter().filter_map(|seat| {
            Some(HasSeat {
                group: seat.group,
                name: seat.name?,
            })
        });
        reads.collect()
    }

    /// Records the verdict as [`VerdictArgs::write`] does, and prints then what the member's earlier reviews missed, which
    /// its next verdict answers for.
    pub fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        self.write(place, store, reads, out)?;
        // The verdict is recorded: a question that can't be read holds nothing up.
        if let Ok(overlooked) = place.acting(store)?.overlooked() {
            out.print(overlooked)?;
        }
        Ok(())
    }

    /// Records the verdict through `store` as `place`'s session, reading GitHub through `reads`, and prints what it
    /// recorded. On a linked PR it prints the thread, then sends the round's findings back to the developer once every
    /// seat has answered the head, or tells the team lead the approvals are complete, and names whom the writer wakes.
    fn write(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let VerdictReads {
            github,
            carry,
            source,
        } = reads;
        let typed = match &self.findings {
            Some(path) => Some(
                Findings::load(path)
                    .map_err(|e| Refusal::new(format!("--findings {e}")))?,
            ),
            None => None,
        };
        let text = self.body_file.as_ref().map(BodyFile::read).transpose()?;
        let held = match &self.subject {
            Subject::Change(_) => Some(store.load(self.id.as_str())?),
            Subject::PullRequest(_)
            | Subject::Release(_)
            | Subject::Push(_)
            | Subject::Route => None,
        };
        let shown = match &held {
            Some(task) => task.link_of(&self.subject),
            None => self.subject.pull_request().cloned(),
        };
        let pr = shown.as_ref();
        let opened = held
            .as_ref()
            .and_then(|task| Some((task, task.unshown(&self.subject)?)));
        let here = opened.map(|(_, opened)| {
            let commits = [&opened.base, &opened.head];
            place.holding(self.here()?, &opened.repo, &commits)
        });
        let here = here.transpose()?;
        let bare = self.decision.is_none() && typed.is_none() && text.is_none();
        if let Some(pr) = pr
            && bare
            && self.note.is_empty()
            && self.checks.0.is_empty()
            && let Some(asked) = self.before(place, store, (github, &source), pr)?
        {
            return out.print(asked);
        }
        let mut words = Vec::new();
        for id in typed.iter().flat_map(Findings::words) {
            let named = id
                .parse::<MessageId>()
                .map_err(|e| Refusal::new(format!("--findings: wrong: {e}")))?;
            let Received { at, message, .. } =
                ask::<ShowRoute>(place.daemon()?, &named, ANSWER)?;
            let Sender::Member(from) = message.envelope.sender else {
                return Err(Refusal::new(format!(
                    "{id} is from no member: name the {:#}'s message",
                    called(TEAM_LEAD)
                )));
            };
            words.push(Word {
                id: id.to_owned(),
                from,
                at,
                text: message.text,
            });
        }
        let config = place.config()?;
        let mut co = Company {
            carry,
            ..place.acting(store)?
        };
        let live = match (pr, &self.sha) {
            (Some(pr), Some(sha)) => {
                let reads = Reads {
                    github,
                    config,
                    approvals: &co.stored_reviews(github),
                };
                Live::read(&reads, pr, Some(sha))
            }
            (None, Some(sha)) => match (opened, &here) {
                (Some((task, opened)), Some(here)) => {
                    Some(Live::opened(task, opened, sha, here))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(pr) = pr
            && live.as_ref().is_some_and(|live| live.draft)
        {
            let read = |path: &PathBuf| {
                fs::read_to_string(path).map_err(|e| {
                    Refusal::new(format!("--findings {}: {e}", path.display()))
                })
            };
            let findings = self.findings.as_ref().map(read).transpose()?;
            let words = Early {
                at: store.now().into(),
                sha: self.sha.clone(),
                decision: self.decision,
                note: self.note.clone(),
                text: text.clone(),
                findings,
            };
            self.wait(place, &co, pr, words)?;
        }
        let critical = match pr {
            Some(pr) => {
                let decision = typed.as_ref().map(Findings::decision).or(self.decision);
                self.critical(
                    &co,
                    pr,
                    live.as_ref(),
                    decision == Some(Decision::Approve),
                )?
            }
            None => None,
        };
        let clone = pr.and_then(|pr| self.at_hand((github, &source), pr, live.as_ref()));
        let clone = clone.as_ref().map(AtHand::checkout).or(here.as_ref());
        let taken = self.taken(place);
        let reading = self.reading(place, taken);
        let judgment = Judgment {
            task_id: self.id.as_str(),
            subject: &self.subject,
            decision: self.decision,
            sha: self.sha.as_ref(),
            checks: &self.checks.0,
            note: &self.note,
            on_behalf: self.on_behalf.as_deref(),
            name: &self.name,
            text: text.as_deref(),
            live: live.as_ref(),
            typed: typed.as_ref(),
            words: &words,
            judged: &[],
            clone,
            taken,
            reading: &reading,
            tasks: None,
        };
        let approves = typed.as_ref().map(Findings::decision).or(self.decision)
            == Some(Decision::Approve);
        let linked = match pr {
            Some(pr) => Some((pr, store.load(self.id.as_str())?)),
            None => None,
        };
        let linted = || {
            let (pr, task) = linked.as_ref()?;
            self.linted(place, task, (pr, live.as_ref()), approves)
        };
        let weighed = co.weigh(github, &judgment, linted)?;
        if let Some(Ring { member, text }) = weighed.rings {
            let rung = Post { place, out }.tell(&member, text, Kind::Prompt);
            Post::landed(rung, format!("telling {member}"));
        }
        let refused = weighed.refused;
        let tasks = match refused {
            Some(_) => None,
            None => Some(co.judge_reviews(&self.id, &self.met)?),
        };
        let judgment = Judgment {
            judged: &weighed.judged,
            tasks: tasks.as_ref(),
            ..judgment
        };
        // A refused verdict is judged all the same, so that its reviewer reads every reason at once.
        let judged = match refused {
            Some(refused) => match co.unrecordable(&judgment) {
                Some(why) => Err((Some(refused), why)),
                None => return Err(refused),
            },
            None => co.verdict(&judgment).map_err(|why| (None, why)),
        };
        let task = match judged {
            Ok(task) => task,
            Err((refused, why)) => {
                let why = match why {
                    CompanyError::ReadFirst(first) => {
                        let shown =
                            pr.zip(clone).map(|at| self.unread(&first, &co, github, at));
                        let unread = shown.transpose().unwrap_or_else(|error| {
                            tracing::warn!(%error, "what the reviewer has to read first is not printed");
                            None
                        });
                        // Where the output takes nothing, that nothing is recorded is said all the same.
                        match unread.map(|unread| out.print(unread)) {
                            Some(Ok(())) => {
                                Refusal::new(format!("{first}. It stands above."))
                            }
                            Some(Err(_)) | None => first.into(),
                        }
                    }
                    why => why.into(),
                };
                return Err(match refused {
                    Some(refused) => refused.and(why),
                    None => why,
                });
            }
        };
        let recorded = task
            .verdicts()
            .next_back()
            .ok_or_else(|| Refusal::new(format!("{} holds no verdict", task.id)))?;
        let member = task.member_id(recorded.session);
        let unsaid = match pr {
            Some(pr) if approves => {
                let head = live
                    .as_ref()
                    .zip(self.sha.as_ref())
                    .and_then(|(live, sha)| live.at(sha));
                let files = head.map(|head| head.files.as_slice()).unwrap_or_default();
                co.word_unsaid(&task, (pr, files), recorded.body)?
            }
            _ => None,
        };
        let change = task.first_name(&self.subject).change();
        // First, so that nobody who reads that it is recorded and no further misses them.
        if let Some(change) = &change {
            out.print(Others::on(&task, change, member, &recorded.body.role))?;
        }
        out.print(Recorded(&task, recorded.body))?;
        out.print(&weighed.said)?;
        if let Some(word) = unsaid {
            out.print(format_args!(
                "This approve says no word on the owner's decision, so the request still waits for yours: {word}\n"
            ))?;
        }
        let Some(change) = &change else {
            return Ok(());
        };
        if let Some(pr) = pr
            && let Err(error) = self.early(place, pr, EarlyDoes::Done)
        {
            tracing::warn!(%error, %pr, "co_cli::cmd::company::verdict: the words written on the draft stay");
        }
        let times = task.verdict_times(change, member, &recorded.body.role);
        if let [.., found, _] = times.as_slice() {
            for word in &words {
                out.print(format_args!(
                    "called no fault by {}\n",
                    word.said(&task, task.judge(change), change, *found)
                ))?;
            }
        }
        if !task.is_held_change(&self.subject) {
            return Ok(());
        }
        let roster = Roster::of(store)?;
        let gone = roster.gone(&place.build().limits().map_err(Refusal::of)?);
        let written = Written {
            task: &task,
            change,
            thread: store.root().join(&task.id).join(Task::thread_path(change)),
            roster: &roster,
            gone: &gone,
        };
        out.print(format_args!("thread: {}\n", written.thread.display()))?;
        let head = live
            .as_ref()
            .zip(self.sha.as_ref())
            .and_then(|(live, sha)| live.at(sha));
        if approves
            && let Some((pr, head)) = pr.zip(head)
            && let Some(asked) = co.decision_to_name(&task, (pr, member), &head.files)
        {
            out.print(format_args!("{asked}\n"))?;
        }
        let mut post = Post { place, out };
        // A verdict at any other commit leaves the head without a review, so the ask for one stays open.
        let at_head = live
            .as_ref()
            .is_some_and(|live| self.sha.as_ref() == Some(&live.head));
        if at_head && let Some(pr) = pr {
            let asked = Asked { task: &task, pr };
            Post::landed(
                post.answer(&asked, task.member_id(recorded.session), recorded.body),
                format!("the answer to the ask for a review of {pr}"),
            );
        }
        // The verdict is recorded: what fails from here on is only said, so nobody gives it a second time.
        for lifted in recorded.body.lifts.keys() {
            let by = task.reviewer(member, recorded.body);
            let text = format!(
                "{by}'s review of {change} judged each finding of your changes there and ends it: read nothing again."
            );
            Post::landed(
                post.tell(lifted, text, Kind::Notice),
                format!("the word to {lifted} that its changes ended"),
            );
        }
        if let Some(critical) = critical {
            let lead = task.lead(&gone).unwrap_or(task.judge(change));
            Post::landed(
                post.tell(lead, critical, Kind::Prompt),
                format!("the word to the team lead why {change} is critical"),
            );
        }
        let round = written.round(co.carry.as_mut(), &mut post);
        Post::landed(round, format!("telling whose move {change} is"));
        Ok(())
    }
}

/// A task's change just after a write on it: whom the round sends its findings back to, the team lead the write completed
/// the approvals for, and whom the writer wakes.
struct Written<'t> {
    task: &'t Task,
    change: &'t ChangeName,
    /// Its thread in the task's folder.
    thread: PathBuf,
    roster: &'t Roster,
    /// Who has no part in the round.
    gone: &'t Absent,
}

impl Written<'_> {
    /// The task as it stood before the event at `index`, read with the same carry.
    fn before(&self, index: usize) -> Result<Task, Refusal> {
        Task::fold(&self.task.id, self.task.events[..index].to_vec())
            .map_err(Refusal::from)
    }

    /// Tells whose move the PR is after the write: its developer once every seat answered, and the daemon of an approve,
    /// which tells the author once every review is in and CI passed; then prints whom the writer wakes. A verdict beside
    /// the seats moves nobody.
    fn round(
        &self,
        carry: &mut dyn Carries<Error = CarryError>,
        post: &mut Post<'_, '_>,
    ) -> Result<(), Refusal> {
        let last = self.task.verdicts().next_back();
        if last.is_some_and(|given| given.body.beside.is_some()) {
            return self.untold(post.out);
        }
        let sent_back = self.send_back(carry).or_else(|e| {
            self.untold(post.out)?;
            Err(e)
        });
        let told = match sent_back? {
            Some((to, text)) => match post.tell(&to, text, Kind::Prompt) {
                Ok(()) => vec![to],
                Err(e) => {
                    // The developer finds the findings in the thread, which `co next` names.
                    Post::landed(
                        Err(e),
                        format!("the message to {to} that changes are asked"),
                    );
                    Vec::new()
                }
            },
            None => {
                if last.is_some_and(|given| given.body.decision == Decision::Approve) {
                    let told = match self.change {
                        ChangeName::PullRequest(pr) => post.approved(pr),
                        ChangeName::Number(_) => self.ready(carry, post),
                    };
                    Post::landed(
                        told,
                        format!(
                            "the word to the author of {} once every review is in",
                            self.change
                        ),
                    );
                }
                Vec::new()
            }
        };
        self.notify(carry, &told, post.out)
    }

    /// Tells the author of a change that no pull request shows of the approve that was its last.
    fn ready(
        &self,
        carry: &mut dyn Carries<Error = CarryError>,
        post: &mut Post<'_, '_>,
    ) -> Result<(), Refusal> {
        let (task, change) = (self.task, self.change);
        let author = task.developer(change, self.gone);
        match author {
            Some(author) if task.turns(carry).complete(change)? => {
                let mut text = format!("{}: every review of {change} is in.", task.id);
                let opened = task.unshown(&change.subject());
                let here = |repo: &Repo| places().iter().any(|place| place.repo == *repo);
                let kind = match opened.is_some_and(|opened| here(&opened.repo)) {
                    true => {
                        text += &format!(" `co change merge {change}` merges it.");
                        Kind::Prompt
                    }
                    false => Kind::Notice,
                };
                post.tell(author, text, kind)
            }
            _ => Ok(()),
        }
    }

    /// Says that the PR's developer did not hear of the `changes` just recorded, and how the writer tells it; nothing
    /// after another verdict, or the developer's own.
    fn untold(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let Some(verdict) = self.task.verdicts().next_back() else {
            return Ok(());
        };
        let writer = self.task.member_id(verdict.session);
        let developer = self.task.developer(self.change, self.gone);
        if let Some(to) = developer
            .filter(|to| *to != writer && verdict.body.decision == Decision::Changes)
        {
            let label = self.label(to);
            out.print(format_args!(
                "{to} ({label}) was not told of your changes: write to it with `co msg send {to} --ask --body-file -`\n"
            ))?;
        }
        Ok(())
    }

    /// Once every seat has answered the head, the PR's developer and the prompt naming the PR, the head,
    /// each reviewer that asked for changes there and the thread, so no reviewer sends its findings itself: on
    /// another member's `changes` with no seat left to answer, or on the answer that left none while a `changes`
    /// stands. None for the author's own verdict, and on a PR merged or closed. The team lead's approve at the head
    /// rules on the `changes` given before it: those bring no message, and a later one names none of them.
    fn send_back(
        &self,
        carry: &mut dyn Carries<Error = CarryError>,
    ) -> Result<Option<(String, String)>, Refusal> {
        let (task, pr) = (self.task, self.change);
        if task.settled.contains_key(pr) {
            return Ok(None);
        }
        let Some(index) = task
            .events
            .iter()
            .rposition(|e| matches!(e.body, Body::Verdict(_)))
        else {
            return Ok(None);
        };
        let event = &task.events[index];
        let Body::Verdict(verdict) = &event.body else {
            return Ok(None);
        };
        let writer = task.member_id(&event.session);
        if task.self_reviewer(pr) == Some(writer)
            || !task.turns(carry).unanswered(pr)?.is_empty()
        {
            return Ok(None);
        }
        if verdict.decision != Decision::Changes
            && self.before(index)?.turns(carry).unanswered(pr)?.is_empty()
        {
            return Ok(None);
        }
        let entries = task.thread(&pr.subject());
        let sha = task.head_of(&pr.subject(), &entries);
        let mut turns = task.turns(carry);
        let lead = turns.reviews(pr, sha)?.get(task.judge(pr)).copied();
        let ballots = turns.ballots(&pr.subject(), sha, None)?;
        let mut objecting = turns.objectors(pr, sha, None)?;
        if let Some(lead) = lead.filter(|lead| lead.decision == Decision::Approve) {
            objecting = turns.fresh(pr, sha, lead, &objecting)?;
        }
        let Some(to) = task.developer(pr, self.gone) else {
            return Ok(None);
        };
        if objecting.iter().all(|(member, _)| *member == to) {
            return Ok(None);
        }
        let by: Vec<String> = objecting
            .iter()
            .map(|(member, role)| {
                let given = ballots
                    .get(&(*member, *role))
                    .map_or("", |v| v.name.as_str());
                self.reviewer(member, &RoleKey::from(*role), given)
            })
            .collect();
        let text = format!(
            "{}: {} asked for changes on {pr} at {}; every seat has answered it, so fold them into one push.\n\
             Findings: {}",
            task.id,
            by.join(", "),
            sha.map_or("", Sha::as_str),
            self.thread.display()
        );
        Ok(Some((to.to_owned(), text)))
    }

    /// A reviewer as a message names one: its position, and the name its verdict was `signed` with, else the task's
    /// name for `member`.
    fn reviewer(&self, member: &str, role: &RoleKey, signed: &str) -> String {
        let name = Some(signed)
            .filter(|name| !name.is_empty())
            .or_else(|| self.task.names.get(member).map(String::as_str))
            .filter(|name| !name.is_empty());
        match name {
            Some(name) => format!("{} ({name})", called(role.as_str())),
            None => called(role.as_str()).to_string(),
        }
    }

    /// `member`'s name on the task, else its role there, else its staff name, else its id.
    fn label<'m>(&'m self, member: &'m str) -> &'m str {
        let labels = [
            self.task.names.get(member).map(String::as_str),
            self.task.members.get(member).map(String::as_str),
            self.roster
                .by_session(member)
                .map(|staff| staff.name.as_str()),
        ];
        let mut named = labels
            .into_iter()
            .flatten()
            .filter(|label| !label.is_empty());
        named.next().unwrap_or(member)
    }

    /// Whom the writer wakes with one SendMessage, and the words; the thread is the record. A standing team
    /// lead the turn names is on no task, so its staff name labels it. A PR merged or closed wakes no one, nor does one
    /// whose reviews are all in: the daemon tells its author. `told` were messaged already.
    fn notify(
        &self,
        carry: &mut dyn Carries<Error = CarryError>,
        told: &[String],
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let (task, pr) = (self.task, self.change);
        let Some(turn) = task.turns(carry).turn(pr)? else {
            return Ok(());
        };
        if turn.who == Who::Merge {
            return Ok(());
        }
        let settled = task.settled.contains_key(pr);
        let wake: Vec<&str> = match (turn.notify.is_empty(), settled) {
            (false, _) => turn.notify.iter().map(String::as_str).collect(),
            (true, true) => Vec::new(),
            (true, false) => task.managers().collect(),
        };
        if settled {
            out.print(format_args!("{}: no one to wake\n", turn.who))?;
        }
        let short = turn.sha.as_ref().map_or("", ShortSha::short_sha);
        for member in wake
            .into_iter()
            .filter(|member| !told.iter().any(|t| t == member))
        {
            let label = self.label(member);
            out.print(format_args!(
                "notify {member} ({label}): your turn: {} at {short}\n",
                self.thread.display()
            ))?;
        }
        Ok(())
    }
}
