//! `co verdict`: a session's verdict in its role on a pull request, a release, a push or the route.

use std::{
    collections::BTreeMap,
    env,
    fmt,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    str::FromStr,
};

use clap::Args;
use co_core::{
    At,
    ChangeName,
    Decision,
    GitDir,
    MANAGER,
    NamesChange as _,
    PullRequestRef,
    Refusal,
    Repo,
    ReviewRound,
    Ruling,
    Sha,
    ShortSha,
    Subject,
    TEAM_LEAD,
    TaskId,
    WordAnswered,
    company::{
        OWNER,
        places,
    },
    daemon::ask,
};
use co_github::{
    GitHub,
    Lent,
    PullRequest,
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
        Looked,
        NoCallers,
        ToReview,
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
    findings::Findings,
    finish::MetAnswer,
    form::{
        Answers,
        Approves,
        Beside,
        DraftWords,
    },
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
        ByThread,
        Carries,
        CarryError,
        Facts,
        FactsAt,
        Needs,
        Of,
        OwnChecks,
        ROUND,
        TAKE_BACK,
        Task,
        Tasks as _,
        Voice,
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
    Rows,
    form::{
        Anew,
        Forms,
        HandIn,
    },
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
use co_review::own_piece::ActOn;

/// What a verdict begins with: the link of a pull request whose form is handed in, or the task of the thing judged.
#[derive(Clone, Debug)]
pub enum Judges {
    /// The form of this pull request.
    Form(PullRequestRef),
    /// Something of this task.
    Of(TaskId),
}

impl FromStr for Judges {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Judges, Refusal> {
        match text.starts_with("https://") {
            true => text.parse().map(Judges::Form).map_err(Refusal::of),
            false => text.parse().map(Judges::Of).map_err(Refusal::of),
        }
    }
}

/// Record this session's role verdict, which answers the PR author's open ask for that review: `co verdict <link>` hands in
/// the form that `co pr take <link>` wrote, and `co verdict <link> approve` fills it in first, by what the line says. A form
/// with gaps, or of an earlier head, records nothing and says why. For whom `co memory on` names, the first hand-in may print what
/// the company's memory holds on the review: where that says so, the same call again records it. After the verdict, `co verdict <link>` writes a form for
/// another one at the same commit, which judges the findings of the first.
#[derive(Debug, Args)]
pub struct VerdictArgs {
    /// The link of the pull request whose form you filled in, alone; or the task, before what you judge of it.
    pub judges: Judges,
    /// PR link, `release:<owner/repo>@<tag>`, `push:<owner/repo>@<branch>`, or `route`; behind the link of a form, `approve`
    /// for a review with nothing to change, which needs no edit of the form.
    #[arg(value_name = "SUBJECT|approve")]
    pub subject: Option<Second>,
    /// With `co verdict <link> approve`: the answers that the form asks for, a line each as `question=answer`, and each
    /// component that the change can affect and that holds, as `held=component: why (path:line)`; - reads standard input.
    /// `co pr take` prints the call with a blank for each of them.
    #[arg(long)]
    answers: Option<BodyFile>,
    #[command(flatten)]
    said: Said,
}

/// What stands behind the first word of a verdict.
#[derive(Clone, Debug)]
pub enum Second {
    /// The thing judged.
    Subject(Subject),
    /// What the form of the link before it decides.
    Decision(Decision),
}

impl FromStr for Second {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Second, Refusal> {
        match text.parse() {
            Ok(decision) => Ok(Second::Decision(decision)),
            Err(_) => text.parse().map(Second::Subject).map_err(Refusal::of),
        }
    }
}

/// What a verdict says.
#[derive(Clone, Debug, Default, Args)]
pub(crate) struct Said {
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
    /// `low`, and its `mend`: `now`, `later` or `leave`. An approve leaves none open that is mended now; those for later go into
    /// rows after the merge.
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
    /// The number of the round that the form hands in, for a review that is asked in rounds: `co verdict <link>` answers with
    /// the question of the next one, which names this call.
    #[arg(long, value_name = "n")]
    pub round: Option<usize>,
}

/// What a verdict leaves to its giver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaves {
    /// It is recorded, and its giver has nothing more to say.
    Nothing,
    /// What was printed asks for more.
    More,
    /// It is recorded, and decides nothing against `changes` that its giver, the team lead, had not heard of.
    Undecided,
    /// Nothing is recorded yet: the question of the review's next round was printed, or what the company's memory holds on it.
    Round,
}

/// What a team lead reads whose approve of the request at this link leaves `changes` undecided ([`Turns::undecided`]).
///
/// [`Turns::undecided`]: co_store::task::Turns::undecided
pub(crate) struct Undecided<'l>(pub(crate) &'l str);

impl fmt::Display for Undecided<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Your approve is recorded, and decides nothing against the changes that others ask for: you had not been told of them \
             before it. The author makes them, unless you approve again at this commit: `co verdict {}` writes the form for that.",
            self.0
        )
    }
}

impl Command for VerdictArgs {
    /// A `changes` stops the work it judges; an approve, a route agreement and a release or push verdict step forward. A form
    /// is read first, and then handed in as a command of its own ([`HandIn`]), which its decision checks.
    fn queue(&self) -> QueueCheck {
        if let Judges::Form(_) = self.judges {
            return QueueCheck::Resolve;
        }
        let typed = || {
            let findings = Findings::load(self.said.findings.as_deref()?).ok()?;
            Some(findings.decision())
        };
        match self.said.decision.or_else(typed) {
            Some(Decision::Changes) => QueueCheck::Stop(Stop::Changes),
            Some(Decision::Approve) | None => QueueCheck::Forward,
        }
    }

    /// Its pull request; a verdict on a release, a push or a route waits on each unread message.
    fn about(&self) -> Option<About> {
        match (&self.judges, &self.subject) {
            (Judges::Form(pr), _)
            | (_, Some(Second::Subject(Subject::PullRequest(pr)))) => {
                Some(About::requests([pr]))
            }
            (Judges::Of(_), _) => None,
        }
    }

    fn acts_on(&self) -> Option<ActOn> {
        let change = match (&self.judges, &self.subject) {
            (Judges::Form(pr), _) => pr.clone().into(),
            (Judges::Of(_), Some(Second::Subject(subject))) => subject.change()?,
            (Judges::Of(_), _) => return None,
        };
        // Without a decision it prints the questions alone, and one for a subagent is the manager's.
        let is_given = matches!(self.judges, Judges::Form(_))
            || self.said.decision.is_some()
            || self.said.findings.is_some();
        is_given.then(|| ActOn::judges(change))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let store = ctx.company.store(&checked)?;
        match self.judged(&ctx.company, store)? {
            Judged::Form(form) => ctx.run(*form),
            Judged::Anew(anew) => {
                Judged::Anew(anew).on_github(ctx, &checked)?;
                Ok(ExitCode::SUCCESS)
            }
            Judged::Given(given) => {
                let request = given.subject.pull_request().cloned();
                let judged = request.zip(given.said.sha.clone());
                Judged::Given(given).on_github(ctx, &checked)?;
                if let Some((pr, head)) = &judged {
                    ctx.tells_brief(pr, head);
                }
                Ok(ExitCode::SUCCESS)
            }
        }
    }
}

/// What a command line judges, read.
pub enum Judged {
    /// What it says itself.
    Given(Box<Given>),
    /// What a form says.
    Form(Box<HandIn>),
    /// Nothing yet: its form was handed in, and another one is to be written.
    Anew(Anew),
}

impl Judged {
    /// Records the verdict as the session of `ctx`, whose command is `checked`, reading GitHub, and answers what it leaves.
    pub(crate) fn on_github<C>(
        self,
        ctx: &mut Context<'_>,
        checked: &Checked<C>,
    ) -> Result<Leaves, Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let reads = VerdictReads {
            github: &github,
            carry: Box::new(place.carry()?.map(Lent::lenient)),
            source: Source::github(place.build().fetches_as()),
        };
        let leaves = self.record(place, place.store(checked)?, reads, &mut *ctx.out)?;
        if leaves != Leaves::Nothing {
            place.leaves_more();
        }
        Ok(leaves)
    }

    /// Records the verdict through `store` as `place`'s session, and prints then what the member's earlier reviews missed,
    /// which its next verdict answers for.
    pub fn record(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<Leaves, Refusal> {
        let leaves = match self {
            Judged::Given(given) => given.write(place, store, reads, out)?,
            Judged::Form(form) => form.record(place, store, reads, out)?,
            Judged::Anew(anew) => return Err(anew.written(place, store, &reads)),
        };
        if leaves == Leaves::Round {
            return Ok(leaves);
        }
        // The verdict is recorded: a question that can't be read holds nothing up.
        let Ok(overlooked) = place.acting(store)?.overlooked() else {
            return Ok(leaves);
        };
        let asked = overlooked.to_string();
        out.print(&asked)?;
        Ok(match asked.is_empty() {
            true => leaves,
            false => Leaves::More,
        })
    }
}

impl VerdictArgs {
    /// What it judges: a form is read from the work folder of the member that `place`'s session is.
    pub fn judged(
        self,
        place: &crate::Company<'_>,
        store: &Store,
    ) -> Result<Judged, Refusal> {
        let VerdictArgs {
            judges,
            subject,
            answers,
            said,
        } = self;
        let is_line = matches!(
            (&judges, &subject),
            (Judges::Form(_), Some(Second::Decision(Decision::Approve)))
        );
        if said.round.is_some() && !matches!(judges, Judges::Form(_)) {
            return Err(Refusal::new(
                "--round goes with the form of a review: `co verdict <link> --round <n>`",
            ));
        }
        if !is_line && answers.is_some() {
            return Err(Refusal::new(
                "--answers goes with `co verdict <link> approve`: any other review says it in its form or its findings",
            ));
        }
        match (judges, subject) {
            (Judges::Of(id), Some(Second::Subject(subject))) => {
                Ok(Judged::Given(Box::new(Given {
                    id,
                    subject,
                    typed: said.typed()?,
                    has_thread: false,
                    rounds: Vec::new(),
                    answers: Vec::new(),
                    said,
                })))
            }
            (Judges::Form(pr), None) => {
                let forms = Forms::of(place, store, said.on_behalf.clone())?;
                match forms.is_absent(&pr) {
                    true => Ok(Judged::Anew(Anew {
                        pr,
                        on_behalf: said.on_behalf,
                    })),
                    false => Ok(Judged::Form(Box::new(HandIn::of(&forms, &pr, said)?))),
                }
            }
            (Judges::Form(pr), Some(Second::Decision(Decision::Approve))) => {
                let forms = Forms::of(place, store, said.on_behalf.clone())?;
                let answers = answers.map(|text| text.parsed::<Answers>()).transpose()?;
                let line = Approves {
                    answers: answers.unwrap_or_default(),
                    checks: said.checks.0.clone(),
                    critical: said.critical.clone(),
                    sha: said.sha.clone(),
                };
                let form = HandIn::approving(&forms, &pr, (line, said))?;
                Ok(Judged::Form(Box::new(form)))
            }
            (Judges::Form(pr), Some(Second::Decision(Decision::Changes))) => {
                Err(Refusal::new(format!(
                    "a `changes` names its findings: write them into the form of the review, then `co verdict {pr} --last`"
                )))
            }
            (Judges::Of(id), None | Some(Second::Decision(_))) => {
                Err(Refusal::new(format!(
                    "`co verdict {id}` names nothing to judge: a pull request's link, `release:…`, `push:…` or `route`"
                )))
            }
            (Judges::Form(pr), Some(Second::Subject(_))) => Err(Refusal::new(format!(
                "the task comes first: `co verdict <task> {pr} …`; `co verdict {pr}` alone hands its form in"
            ))),
        }
    }
}

/// The questions about the pull request `read` that this session answers as its reviewer.
pub(crate) struct Asking<'r, G> {
    pub(crate) place: &'r crate::Company<'r>,
    pub(crate) co: &'r Company<'r>,
    pub(crate) github: &'r G,
    pub(crate) source: &'r Source,
    pub(crate) read: &'r PullRequest,
    pub(crate) on_behalf: Option<&'r str>,
}

impl<G: GitHub> Asking<'_, G> {
    /// Them, recorded as asked in `task`; none where the settings hold none for a reviewer. Its callers are followed in the
    /// current directory where that is a clone.
    pub(crate) fn asked(&self, task: &TaskId) -> Result<Option<ToReview>, Refusal> {
        let PullRequest {
            reference: pr,
            head_sha: head,
            base_sha,
            ..
        } = self.read;
        let commits: Vec<&Sha> = [head].into_iter().chain(base_sha).collect();
        let clone = env::current_dir()
            .ok()
            .map(|here| AtHand::of(Checkout::at(here), self.source, &pr.repo, &commits));
        let followed = InClone::now(self.place).zip(clone.as_ref());
        let followed = followed.map(|(one, clone)| one.over(clone.checkout(), self.read));
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |one| one);
        let at = AskedAt {
            task_id: task.as_str(),
            pr,
            sha: head,
            callers,
            linted: None,
            kept: None,
        };
        Ok(self.co.ask_reviewer(self.github, at, self.on_behalf)?)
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

impl Said {
    /// What it says beside a form.
    pub(crate) fn beside(&self) -> Beside<'_> {
        Beside {
            checks: &self.checks.0,
            critical: self.critical.as_deref(),
            met: &self.met,
            clone: self.clone.as_deref(),
        }
    }

    /// The review of the file that `--findings` names.
    fn typed(&self) -> Result<Option<Findings>, Refusal> {
        let read = self.findings.as_deref().map(Findings::load).transpose();
        read.map_err(|e| Refusal::new(format!("--findings {e}")))
    }
}

impl crate::Company<'_> {
    /// What the lints and the kept checks say of `pr` between `base` and `head`.
    pub(crate) fn looked(&self, pr: &PullRequestRef, base: Sha, head: Sha) -> Looked {
        let change = LintAsk {
            repo: pr.repo.clone(),
            base: base.clone(),
            head: head.clone(),
            pr: Some(pr.clone()),
        };
        let kept = self.kept_at(&change).unwrap_or_else(|error| {
            tracing::warn!(%pr, %error, "the checks that the repository keeps are not read");
            None
        });
        Looked {
            linted: self.lints_say(pr, base, head),
            kept,
        }
    }

    /// What the lints say of `pr` between `base` and `head`; none where nobody is asked about it, or nobody tells: the log
    /// says why.
    fn lints_say(&self, pr: &PullRequestRef, base: Sha, head: Sha) -> Option<Linted> {
        let linted = self.lint_rules().and_then(|rules| match rules.ask() {
            true => {
                let repo = pr.repo.clone();
                let pr = Some(pr.clone());
                self.linted_at(&LintAsk {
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
}

/// A verdict to record.
pub struct Given {
    pub(crate) id: TaskId,
    pub(crate) subject: Subject,
    /// Its typed fields, read.
    pub(crate) typed: Option<Findings>,
    /// Whether its giver has the thread, with what others ask to change.
    pub(crate) has_thread: bool,
    /// The rounds of the review.
    pub(crate) rounds: Vec<ReviewRound>,
    /// Its answers to the words of the coworker who opened the request.
    pub(crate) answers: Vec<WordAnswered>,
    pub(crate) said: Said,
}

impl Given {
    /// The current directory, where that is a clone of `repo`.
    pub(crate) fn clone_here(repo: &Repo) -> Option<PathBuf> {
        let here = env::current_dir().ok()?;
        (GitDir::of(&here)?.github_origin().as_ref() == Some(repo)).then_some(here)
    }

    /// The clone the review is measured in, with the head and the base of `pr` as `live` has them: the one named, else the
    /// current directory where that is a clone of the repository.
    fn at_hand(
        &self,
        (github, source): (&impl GitHub, &Source),
        pr: &PullRequestRef,
        live: Option<&Live>,
    ) -> Option<AtHand> {
        let named = self.said.clone.clone();
        let named = named.or_else(|| Given::clone_here(&pr.repo))?;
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
        let here = match &self.said.clone {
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
                    on_behalf: self.said.on_behalf.as_deref(),
                })?
                .to_string()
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
                co.too_early(self.id.as_str(), pr, self.said.on_behalf.as_deref())?
        {
            return Err(refused);
        }
        let head = read.head_sha.clone();
        if let Some(sha) = self.said.sha.as_ref().filter(|sha| **sha != head) {
            return Err(Refusal::new(format!("{pr} is at {head}, not at {sha}.")));
        }
        let asking = Asking {
            place,
            co: &co,
            github,
            source,
            read: &read,
            on_behalf: self.said.on_behalf.as_deref(),
        };
        let asked = asking.asked(&self.id)?.map(|asked| asked.said);
        let word = match co.reviewer(pr, self.said.on_behalf.as_deref()) {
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
            .zip(self.said.sha.as_ref())
            .and_then(|(live, sha)| live.at(sha));
        let role = match co.reviewer(pr, self.said.on_behalf.as_deref()) {
            Ok(reviewer) => Some(reviewer.role),
            // The verdict itself says why.
            Err(CompanyError::Refused(_)) => None,
            Err(other) => return Err(other.into()),
        };
        let mut unsaid = match head.zip(role).filter(|_| approves) {
            Some((head, role)) => {
                let merge = &co.config.approvals.merge;
                merge.asked_of(&pr.repo, role.as_str(), &head.files)
            }
            None => BTreeMap::new(),
        };
        unsaid.retain(|check, _| !self.said.checks.0.iter().any(|said| said == check));
        let asked: Vec<String> = unsaid
            .iter()
            .map(|(check, paths)| format!("`{check}`: {}", paths.join(", ")))
            .collect();
        let asked = asked.join("; ");
        match &self.said.critical {
            None if unsaid.is_empty() => Ok(None),
            None => {
                let lacks: Vec<&str> = unsaid.into_keys().collect();
                let checks: Vec<&str> = self
                    .said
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

    /// Refuses the verdict on `pr`, a draft, unless it is its author's, and writes what `words` say into the form of its
    /// review.
    fn wait(
        &self,
        (place, store): (&crate::Company<'_>, &Store),
        co: &Company<'_>,
        pr: &PullRequestRef,
        words: DraftWords,
    ) -> Result<(), Refusal> {
        let Some(refused) =
            co.too_early(self.id.as_str(), pr, self.said.on_behalf.as_deref())?
        else {
            return Ok(());
        };
        if !words.speaks() {
            return Err(refused);
        }
        let forms = Forms::of(place, store, self.said.on_behalf.clone());
        Err(Refusal::new(
            match forms.and_then(|forms| forms.begin(&self.id, pr, words)) {
                Ok(form) => format!(
                    "{refused} Your words lie in the form of its review, {}: `co` tells you once the request is ready.",
                    form.display()
                ),
                Err(error) => format!("{refused} Your words are not kept: {error}"),
            },
        ))
    }

    /// What the lints and the kept checks say of the change at the live head, for an approve of a member's request; none
    /// where nobody is asked about it, or nobody tells: the log says why.
    fn looked(
        &self,
        place: &crate::Company<'_>,
        task: &Task,
        (pr, live): (&PullRequestRef, Option<&Live>),
        approves: bool,
    ) -> Looked {
        let skips =
            !approves || !task.prs.contains_key(pr) || task.outside.contains_key(pr);
        let between = || {
            let head = self.said.sha.clone()?;
            let base = live?.at(&head)?.base_sha.clone()?;
            Some((base, head))
        };
        match between().filter(|_| !skips) {
            Some((base, head)) => place.looked(pr, base, head),
            None => Looked::default(),
        }
    }

    /// Since when this session has the review of the change judged. A daemon that does not tell holds no verdict up.
    fn taken(&self, place: &crate::Company<'_>) -> Option<At> {
        let change = self.subject.change()?;
        if self.said.on_behalf.is_some() {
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

    /// Refuses a verdict on a change that its reviewer's conversation lost to a compaction: a summary alone is no review. Not
    /// where that is not known, as for a verdict that a member records for another.
    fn stands(
        &self,
        (place, store): (&crate::Company<'_>, &Store),
        pr: Option<&PullRequestRef>,
    ) -> Result<(), Refusal> {
        let Some((pr, sha)) = pr.zip(self.said.sha.as_ref()) else {
            return Ok(());
        };
        if self.said.on_behalf.is_some() {
            return Ok(());
        }
        // Whoever is no standing member has no forms.
        let Ok(forms) = Forms::of(place, store, None) else {
            return Ok(());
        };
        let is_lost = forms.is_lost(place, pr, sha).unwrap_or_else(|error| {
            tracing::warn!(%error, %pr, "whether the change stands in its reviewer's conversation is not known");
            false
        });
        match is_lost {
            true => Err(Refusal::new(format!(
                "no verdict is recorded: the change of {pr} at {sha} stands in this conversation no more, which was compacted, or what it \
                 was given does not read. `co pr take {pr}` prints it again: read it, mend your review where it changes that, then the same call again."
            ))),
            false => Ok(()),
        }
    }

    /// Records the verdict through `store` as `place`'s session, reading GitHub through `reads`, and prints what it
    /// recorded. On a linked PR it prints the thread, then sends the round's findings back to the developer once every
    /// seat has answered the head, or tells the team lead the approvals are complete, and names whom the writer wakes.
    pub(crate) fn write(
        self,
        place: &crate::Company<'_>,
        store: &Store,
        reads: VerdictReads<'_, impl GitHub>,
        out: &mut dyn Write,
    ) -> Result<Leaves, Refusal> {
        let VerdictReads {
            github,
            carry,
            source,
        } = reads;
        let typed = &self.typed;
        let text = self
            .said
            .body_file
            .as_ref()
            .map(BodyFile::read)
            .transpose()?;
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
        let bare = self.said.decision.is_none() && typed.is_none() && text.is_none();
        if let Some(pr) = pr
            && bare
            && self.said.note.is_empty()
            && self.said.checks.0.is_empty()
            && let Some(asked) = self.before(place, store, (github, &source), pr)?
        {
            out.print(asked)?;
            return Ok(Leaves::More);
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
        let live = match (pr, &self.said.sha) {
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
        self.stands((place, store), pr)?;
        if let Some((pr, sha)) = pr.zip(self.said.sha.as_ref())
            && live.as_ref().is_some_and(|live| live.draft)
        {
            let read = |path: &PathBuf| {
                fs::read_to_string(path).map_err(|e| {
                    Refusal::new(format!("--findings {}: {e}", path.display()))
                })
            };
            let findings = self.said.findings.as_ref().map(read).transpose()?;
            let words = DraftWords {
                sha: sha.clone(),
                decision: self.said.decision,
                note: self.said.note.clone(),
                text: text.clone(),
                findings,
            };
            self.wait((place, store), &co, pr, words)?;
        }
        let critical = match pr {
            Some(pr) => {
                let decision = typed
                    .as_ref()
                    .map(Findings::decision)
                    .or(self.said.decision);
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
            decision: self.said.decision,
            sha: self.said.sha.as_ref(),
            checks: &self.said.checks.0,
            note: &self.said.note,
            on_behalf: self.said.on_behalf.as_deref(),
            name: &self.said.name,
            text: text.as_deref(),
            live: live.as_ref(),
            typed: typed.as_ref(),
            words: &words,
            judged: &[],
            kept: &[],
            answers: &self.answers,
            clone,
            taken,
            rounds: &self.rounds,
            reading: &reading,
            tasks: None,
        };
        let approves = typed
            .as_ref()
            .map(Findings::decision)
            .or(self.said.decision)
            == Some(Decision::Approve);
        let linked = match pr {
            Some(pr) => Some((pr, store.load(self.id.as_str())?)),
            None => None,
        };
        let looked = || {
            let looked = linked.as_ref().map(|(pr, task)| {
                self.looked(place, task, (pr, live.as_ref()), approves)
            });
            looked.unwrap_or_default()
        };
        let weighed = co.weigh(github, &judgment, looked)?;
        if let (Some(text), Some(pr)) = (weighed.rings, pr) {
            let told = Post { place, out }.tell_author(&co, pr, text);
            Post::landed(told, format!("the word to the author of {pr}"));
        }
        let refused = weighed.refused;
        let reviews = match refused {
            Some(_) => None,
            None => Some(co.judge_reviews(&self.id, &self.said.met)?),
        };
        let judgment = Judgment {
            judged: &weighed.judged,
            kept: &weighed.kept,
            tasks: reviews.as_ref().map(|reviews| &reviews.tasks),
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
                let is_recorded = reviews.is_some_and(|reviews| reviews.is_recorded);
                let why = match is_recorded {
                    true => why.and(Refusal::new(
                        "The answers by `--met` are recorded: say none of them again.",
                    )),
                    false => why,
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
        let voice = Voice::of(member, recorded.body);
        let unsaid = match pr {
            Some(pr) if approves => {
                let head = live
                    .as_ref()
                    .zip(self.said.sha.as_ref())
                    .and_then(|(live, sha)| live.at(sha));
                let files = head.map(|head| head.files.as_slice()).unwrap_or_default();
                co.word_unsaid(&task, (pr, files), recorded.body)?
            }
            _ => None,
        };
        let change = task.first_name(&self.subject).change();
        let mut leaves = Leaves::Nothing;
        // First, so that nobody who reads that it is recorded and no further misses them.
        if let Some(change) = change.as_ref().filter(|_| !self.has_thread) {
            let others = Others::on(&task, change, voice, &recorded.body.role);
            if !others.is_empty() {
                leaves = Leaves::More;
            }
            out.print(others)?;
        }
        out.print(Recorded(&task, recorded.body))?;
        out.print(&weighed.said)?;
        if let Some(word) = unsaid {
            leaves = Leaves::More;
            out.print(format_args!(
                "This approve says no word on the owner's decision, so the request still waits for yours: {word}\n"
            ))?;
        }
        let Some(change) = &change else {
            return Ok(leaves);
        };
        let is_undecided = approves && recorded.body.role == *task.judge(change) && {
            let mut turns = task.turns(co.carry.as_mut());
            let undecided =
                turns.undecided(change, self.said.sha.as_ref(), recorded.body);
            // The verdict is recorded: a carry that does not read holds nothing up.
            undecided.is_ok_and(|undecided| !undecided.is_empty())
        };
        // Whoever is no standing member has no forms.
        if let Some(pr) = pr
            && let Ok(forms) = Forms::of(place, store, self.said.on_behalf.clone())
            && let Err(error) = forms.end_draft(pr)
        {
            tracing::warn!(%error, %pr, "co_cli::cmd::company::verdict: the form begun on the draft stays");
        }
        let times = task.verdict_times(change, voice, &recorded.body.role);
        if let [.., found, _] = times.as_slice() {
            for word in &words {
                out.print(format_args!(
                    "called no fault by {}\n",
                    word.said(&task, task.judge(change), change, *found)
                ))?;
            }
        }
        if !task.is_held_change(&self.subject) {
            return Ok(leaves);
        }
        let roster = Roster::of(store)?;
        let gone = roster.gone(&place.build().limits().map_err(Refusal::of)?);
        let at = live.as_ref().zip(self.said.sha.as_ref());
        let at = at.and_then(|(live, sha)| Some((sha, live.at(sha)?)));
        let head = at.map(|(_, head)| head);
        let now = match pr.zip(at) {
            Some((pr, (sha, head))) => {
                let table = &config.approvals.merge;
                // The other tasks that link it are read only where this one lets its author stand for them.
                let own = table.on_own_checks(&pr.repo, &task.id) && {
                    let listing = store.tasks()?;
                    let links = listing.iter().filter(|task| task.prs.contains_key(pr));
                    OwnChecks::<()>::allowed(table, pr, links)
                };
                Some(FactsAt {
                    sha,
                    facts: Facts {
                        config,
                        repo: &pr.repo,
                        paths: Some(&head.files),
                        own,
                        is_merged: false,
                    },
                })
            }
            None => None,
        };
        let written = Written {
            task: &task,
            change,
            thread: store.root().join(&task.id).join(Task::thread_path(change)),
            roster: &roster,
            gone: &gone,
            now,
            files: head.map(|head| head.files.as_slice()),
        };
        out.print(format_args!("thread: {}\n", written.thread.display()))?;
        if approves
            && let Some((pr, head)) = pr.zip(head)
            && let Some(asked) = co.decision_to_name(&task, (pr, member), &head.files)
        {
            leaves = Leaves::More;
            out.print(format_args!("{asked}\n"))?;
        }
        let mut post = Post { place, out };
        // A verdict at any other commit leaves the head without a review, so the ask for one stays open.
        let at_head = live
            .as_ref()
            .is_some_and(|live| self.said.sha.as_ref() == Some(&live.head));
        if at_head && let Some(pr) = pr {
            let asked = Asked {
                task: &task,
                pr,
                hears: written.hears(),
            };
            Post::landed(
                post.answer(&asked, task.member_id(recorded.session), recorded.body),
                format!("the answer to the ask for a review of {pr}"),
            );
        }
        // The verdict is recorded: what fails from here on is only said, so nobody gives it a second time.
        if let Some(critical) = critical {
            let lead = task.lead(&gone).unwrap_or(MANAGER);
            Post::landed(
                post.tell(lead, critical, Kind::Prompt),
                format!("the word to {lead} why {change} is critical"),
            );
        }
        let round = written.round(&mut co, &mut post).map(|left| {
            if left == Leaves::More {
                leaves = Leaves::More;
            }
        });
        Post::landed(round, format!("telling whose move {change} is"));
        if is_undecided {
            // Behind a form its reader gets this below what the others ask.
            if !self.has_thread {
                post.out.print(Undecided(&change.to_string()))?;
            }
            return Ok(Leaves::Undecided);
        }
        Ok(leaves)
    }
}

/// What is told once every review of a change that no pull request shows is in.
pub struct ReviewsIn<'t> {
    /// The task of the change.
    pub task: &'t Task,
    /// The change.
    pub change: &'t ChangeName,
    /// Who is told: a member of the task, or the role of the managers while nobody who may lead it is at work.
    pub to: &'t str,
    /// The roles that merge it, by the settings.
    pub owners: Vec<&'t str>,
    /// Whose merge it is; none where its files were not read.
    pub whose: Option<Ruling>,
    /// Whether `co change merge` merges it, as it does in a repository of this computer.
    pub merges_here: bool,
    /// The staff.
    pub roster: &'t Roster,
    /// Who of it runs no task.
    pub gone: &'t Absent,
}

impl fmt::Display for ReviewsIn<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (id, change) = (&self.task.id, self.change);
        write!(f, "{id}: every review of {change} is in.")?;
        if !self.merges_here {
            return Ok(());
        }
        write!(f, " `co change merge {change}` merges it")?;
        let mut owners = self.owners.clone();
        match &self.whose {
            Some(Ruling::Company) => {}
            Some(Ruling::Manager(_)) => owners.retain(|role| *role == MANAGER),
            Some(Ruling::Owner(why)) => {
                return write!(f, " once {OWNER} says yes to it: {why}.");
            }
            None => return f.write_str("."),
        }
        let at_work = self.task.holding(&owners, self.gone);
        if at_work.contains(&self.to) {
            return f.write_str(".");
        }
        let named: Vec<String> =
            owners.iter().map(|role| called(role).to_string()).collect();
        write!(f, ", for a {} of {id} alone", named.join(" or "))?;
        if self.to == MANAGER {
            write!(f, ", and nobody who leads {id} is at work")?;
        }
        f.write_str(".")?;
        let mut at_work = at_work
            .into_iter()
            .filter_map(|member| self.roster.by_session(member));
        if let Some(member) = at_work.next() {
            let name = &member.name;
            return write!(f, " {name} may and is at work: ask {name} to merge it.");
        }
        let resting = self.task.members.iter().filter(|(member, role)| {
            owners.contains(&role.as_str()) && !self.gone.has(member)
        });
        let resting = resting.filter_map(|(member, _)| self.roster.by_session(member));
        for member in resting {
            let name = &member.name;
            write!(
                f,
                " `co staff rest {name} --end` brings {name} back: then ask {name} to merge it."
            )?;
        }
        write!(
            f,
            " A {} joins {id} by taking a row that is free for one: `co take {id} <row>`.",
            called(MANAGER)
        )
    }
}

/// A task's change just after a write on it: who hears of the write by itself, and whom the writer wakes.
struct Written<'t> {
    task: &'t Task,
    change: &'t ChangeName,
    /// Its thread in the task's folder.
    thread: PathBuf,
    roster: &'t Roster,
    /// Who has no part in the round.
    gone: &'t Absent,
    /// What the write read of it at the commit it names; none where it read no files.
    now: Option<FactsAt<'t>>,
    /// The files that it changes at its head; none where they were not read.
    files: Option<&'t [String]>,
}

impl Written<'_> {
    /// Says whose move the PR is after the write: the daemon hears of an approve, and tells the author once every review
    /// is in and CI passed; it tells the author of `changes` at the end of the round, which is printed. Then prints whom
    /// the writer wakes. A verdict beside the seats moves nobody, and may leave its writer a message to send.
    fn round(
        &self,
        co: &mut Company<'_>,
        post: &mut Post<'_, '_>,
    ) -> Result<Leaves, Refusal> {
        let last = self.task.verdicts().next_back();
        if last.is_some_and(|given| given.body.beside.is_some()) {
            return self.untold(post.out);
        }
        match last.map(|given| given.body.decision) {
            Some(Decision::Approve) => {
                let told = match self.change {
                    ChangeName::PullRequest(pr) => post.approved(pr),
                    ChangeName::Number(_) => self.ready(co, post),
                };
                Post::landed(
                    told,
                    format!(
                        "the word to the author of {} once every review is in",
                        self.change
                    ),
                );
            }
            Some(Decision::Changes) => self.later(post.out)?,
            None => {}
        }
        self.notify(co.carry.as_mut(), post.out)?;
        Ok(Leaves::Nothing)
    }

    /// Who hears of the `changes` just recorded at the end of the round: the PR's developer, or who hears in its place. None
    /// after that one's own, after another verdict or one beside the seats, nor on a PR merged or closed.
    fn hears(&self) -> Option<&str> {
        let given = self.task.verdicts().next_back()?;
        if given.body.decision != Decision::Changes
            || given.body.beside.is_some()
            || self.task.settled.contains_key(self.change)
        {
            return None;
        }
        let writer = self.task.member_id(given.session);
        let hears = self.task.hears_of(self.change, self.gone);
        hears.filter(|to| *to != writer)
    }

    /// Says when whoever hears of the `changes` just recorded does.
    fn later(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        if let Some(to) = self.hears() {
            out.print(format_args!(
                "{} hears of your changes by itself: once every seat has its verdict, or {} minutes after the first \
                 changes at this commit, and {} minutes after yours at the earliest\n",
                self.named(to),
                ROUND.as_secs() / 60,
                TAKE_BACK.as_secs() / 60
            ))?;
        }
        Ok(())
    }

    /// Tells the author of a change that no pull request shows, or who hears in its place, of the approve that was its last.
    fn ready(
        &self,
        co: &mut Company<'_>,
        post: &mut Post<'_, '_>,
    ) -> Result<(), Refusal> {
        let (task, change) = (self.task, self.change);
        match task.hears_of(change, self.gone) {
            Some(to)
                if task
                    .turns(co.carry.as_mut())
                    .by(&ByThread)
                    .complete(change)? =>
            {
                let opened = task.unshown(&change.subject());
                let here = |repo: &Repo| places().iter().any(|place| place.repo == *repo);
                let merges_here = opened.is_some_and(|opened| here(&opened.repo));
                let whose = opened.zip(self.files).map(|(opened, files)| {
                    let listing = co.store.tasks()?;
                    co.whose_here((task, &listing), opened, files)
                });
                // The word goes out all the same.
                let whose = whose.transpose().unwrap_or_else(|error: CompanyError| {
                    tracing::warn!(%error, %change, "whose merge it is is not said");
                    None
                });
                let rows = task.rows_of(change, Of::Work);
                let is_row =
                    |at: &str| rows.iter().any(|row| at == format!("{}/{row}", task.id));
                let reader = Post::reader(co, Rows { task, rows })?;
                let text = ReviewsIn {
                    task,
                    change,
                    // At a row the author reads it, or who goes on with the work.
                    to: if is_row(&reader) { to } else { &reader },
                    owners: co.merge_owners(),
                    whose,
                    merges_here,
                    roster: self.roster,
                    gone: self.gone,
                };
                let kind = match merges_here {
                    true => Kind::Prompt,
                    false => Kind::Notice,
                };
                let me = task.member_id(&co.session.id);
                post.tell_reader(me, &reader, text.to_string(), kind)
            }
            _ => Ok(()),
        }
    }

    /// Says that the PR's developer, or who hears in its place, did not hear of the `changes` just recorded, and how the
    /// writer tells it, which it leaves to the writer; nothing after another verdict, or that one's own.
    fn untold(&self, out: &mut dyn Write) -> Result<Leaves, Refusal> {
        let Some(verdict) = self.task.verdicts().next_back() else {
            return Ok(Leaves::Nothing);
        };
        let writer = self.task.member_id(verdict.session);
        let hears = self.task.hears_of(self.change, self.gone);
        if let Some(to) =
            hears.filter(|to| *to != writer && verdict.body.decision == Decision::Changes)
        {
            let named = self.named(to);
            let rows = self.task.rows_of(self.change, Of::Work);
            let piece = rows.first().map(|row| format!("{}/{row}", self.task.id));
            let at = piece.as_deref().unwrap_or(MANAGER);
            out.print(format_args!(
                "{named} was not told of your changes: write to it with `co msg send {at} --ask --body-file -`\n"
            ))?;
            return Ok(Leaves::More);
        }
        Ok(Leaves::Nothing)
    }

    /// `member` with its label in brackets, where that says more.
    fn named(&self, member: &str) -> String {
        match self.label(member) {
            label if label == member => member.to_owned(),
            label => format!("{member} ({label})"),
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
    /// whose reviews are all in, nor the author of one with `changes`: the daemon tells both.
    fn notify(
        &self,
        carry: &mut dyn Carries<Error = CarryError>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let (task, pr) = (self.task, self.change);
        if let Some(settled) = task.settled.get(pr) {
            out.print(format_args!("{}: no one to wake\n", settled.body.state))?;
            return Ok(());
        }
        let needs: &dyn Needs = match &self.now {
            Some(now) => now,
            None => &ByThread,
        };
        let Some(turn) = task.turns(carry).by(needs).turn(pr)? else {
            return Ok(());
        };
        if turn.is_complete() {
            return Ok(());
        }
        let told = !task
            .turns(carry)
            .objectors(pr, turn.sha.as_ref(), None)?
            .is_empty();
        let developer = task.developer(pr, self.gone);
        let wake: Vec<&str> = if turn.notify.is_empty() {
            task.managers().collect()
        } else {
            turn.notify.iter().map(String::as_str).collect()
        };
        let short = turn.sha.as_ref().map_or("", ShortSha::short_sha);
        for member in wake
            .into_iter()
            .filter(|member| !told || Some(*member) != developer)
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
