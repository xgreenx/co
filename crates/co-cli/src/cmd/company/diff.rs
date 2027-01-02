//! `co pr diff`: a change as its reviewer reads it.

use std::{
    collections::BTreeSet,
    env,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::{
    ChangeName,
    Clock as _,
    NamesChange as _,
    PullRequestRef,
    Refusal,
    RoleKey,
    Scope,
    Sha,
    Subject,
    SubjectError,
    SystemClock,
    TEAM_LEAD,
    WholeSteps,
};
use co_github::{
    GitHub,
    Source,
    github::pull_request::PullRequest,
};
use co_messages::queue::QueueCheck;
use co_review::{
    answers::{
        Callers,
        NoCallers,
    },
    change::{
        AtHand,
        Checkout,
    },
    company::Company,
    diff::{
        Change,
        DiffAsk,
        Shown,
        Whole,
    },
    handed::{
        Handed,
        HasWords,
    },
    kept::{
        Held,
        Look,
    },
    reading::{
        Head,
        Patches,
        Printed,
        Reading,
        Room,
    },
};
use co_run::{
    Files,
    Runs,
};
use co_store::{
    store::ReadStore,
    task::{
        SINCE_LINKS,
        SINCE_SHARE,
        Tasks as _,
    },
};

use super::own_words::ToldOnce;
use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        callers::InClone,
        daemon::copies::StateCopies,
        doers::FetchesAs as _,
        lints::ToPost as _,
        msg::Print,
    },
};

/// A change as a seat reviews it: its base, head, merge base, files and diff from a clone, and none
/// of its title, description or thread. A file of a PR that the `.gitattributes` of the default branch mark
/// `linguist-generated` is named with its size, in place of its text.
#[derive(Debug, Args)]
pub struct DiffArgs {
    /// PR link, or the number of a change without one: C-0001. A push has none: `co pr push` without --seen prints its
    /// change.
    #[arg(value_parser = DiffArgs::named)]
    change: ChangeName,
    /// The folder to read it in; default: the current directory. A commit of a PR that no clone of its repository holds there
    /// is fetched from GitHub, and nothing is written to the folder.
    #[arg(long, default_value = ".")]
    clone: PathBuf,
    /// Only what changed since your own last typed verdict on it.
    #[arg(long, help = DiffArgs::since_help())]
    since: bool,
    /// Manager only: the position of the subagent it runs, whose verdicts `--since` and the printed findings
    /// follow.
    #[arg(long = "for")]
    on_behalf: Option<String>,
}

/// Who reads a change.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reader<'c> {
    /// Whether they read it as a team lead, who gets the change alone.
    pub(crate) leads: bool,
    /// Up to which step callers stand whole, where they asked for a level.
    pub(crate) callers: Option<WholeSteps>,
    /// The daemon's copy that holds the commit under review; none where that lacks it.
    pub(crate) copy: Option<&'c Path>,
}

impl<'c> Reader<'c> {
    /// One of the review that counts for `role`.
    pub(crate) fn of(
        role: Option<&RoleKey>,
        callers: Option<WholeSteps>,
        copy: Option<&'c Path>,
    ) -> Reader<'c> {
        Reader {
            leads: role.is_some_and(|role| *role == TEAM_LEAD),
            callers,
            copy,
        }
    }

    /// Up to which step callers stand whole for them, where the settings say `usual`; none where the change stands alone.
    fn steps(self, usual: WholeSteps) -> Option<WholeSteps> {
        self.callers.or((!self.leads).then_some(usual))
    }
}

impl Command for DiffArgs {
    fn queue(&self) -> QueueCheck {
        // It records which questions it put, and waits on nothing.
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let cwd = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let co = place.showing()?;
        let runs = Runs::home(&place.records_home()?)?;
        let pr = match self.found(&co)? {
            Found::Branch(change) => {
                let clone = Checkout::at(cwd.join(&self.clone));
                let commits = [&change.base, &change.head];
                let clone = place.holding(clone, &change.repo, &commits)?;
                let told = self.read(&co, (&change, &clone), &runs, HasWords::NOTHING)?;
                ctx.out.print(told.said())?;
                return Ok(ExitCode::SUCCESS);
            }
            Found::Request(pr) => pr,
        };
        let github = place.github()?.with_reserve();
        let acting = || place.judging(place.store(&checked)?);
        let source = Source::github(place.build().fetches_as());
        let followed = InClone::of(place, &pr.repo, &cwd.join(&self.clone));
        let state = place.state_dir()?;
        let linted = |pull: &PullRequest| {
            let rules = place.lint_rules()?;
            let linted = place.linted_outside(pull)?;
            Ok(linted.map(|linted| linted.to_post(&rules)))
        };
        let place = (&*cwd, &*state, linted, &runs);
        ctx.out.print(self.diff(
            (&co, &pr),
            acting,
            (&github, &source, followed),
            place,
        )?)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// What the name of a change stands for.
enum Found {
    /// A branch that no pull request shows.
    Branch(Change),
    /// A pull request.
    Request(PullRequestRef),
}

/// A change as its reviewer reads it.
pub(crate) struct ToRead {
    pub(crate) reading: Reading,
    /// How much of the change its reader has with it.
    pub(crate) scope: Scope,
    /// What its reader has of the change once they read all its parts, which it does not name.
    pub(crate) look: Look,
    /// Whether it rests on the look that it was given.
    pub(crate) rests: bool,
    /// Whether something of it stands there by its name alone.
    pub(crate) by_names: bool,
}

/// A change as it was read, with what its reader is told beside it.
struct Told {
    shown: Shown,
    /// The commit where the whole change begins.
    start: Sha,
    /// What it is for, or why that did not read; none for its author, and for who has no role in its task.
    handed: Option<String>,
    /// The marks of the owner's messages that stand in that.
    words: BTreeSet<String>,
    /// Its patches with each changed function whole, for a review.
    whole: Option<String>,
}

/// A pull request as it was read.
struct Asked {
    pull: PullRequest,
    clone: AtHand,
    told: Told,
}

impl Asked {
    /// Its text with `said` before it, and with who calls what it changes as `followed` knows; only what is new to its
    /// reader, where `look` is an earlier one that they have.
    fn reading(
        self,
        said: &str,
        followed: Option<InClone>,
        (printed, room, reader): (Printed, Room, Reader<'_>),
        look: Option<&Look>,
    ) -> Result<ToRead, Refusal> {
        let Asked { pull, clone, told } = self;
        let clone = clone.checkout();
        let (pr, head) = (&pull.reference, &pull.head_sha);
        let answer = followed.and_then(|one| {
            let one = one.over(clone, &pull);
            match &told.shown.since {
                Some(since) => one.since(since.clone()),
                None => one,
            }
            .reaches(pr, head)
        });
        let base = match &told.shown.since {
            Some(since) => since.clone(),
            None => told.start.clone(),
        };
        let held = look.map(|look| {
            let held = Held::at(look, clone, (&base, head), &told.shown.diff);
            held.map_err(|why| look.told_whole(&why))
        });
        let (held, why) = match held.transpose() {
            Ok(held) => (held, String::new()),
            Err(why) => (None, why),
        };
        let at = Head {
            clone,
            commit: head,
            pr,
            copy: reader.copy,
        };
        let about = told.about();
        let mut words = look.map(|look| look.words.clone()).unwrap_or_default();
        words.extend(told.words.iter().cloned());
        let room = Room {
            taken: room.taken + why.len() + about.len(),
            ..room
        };
        let about = format!("{why}{said}{about}");
        let plain = &told.shown.diff;
        let whole = told.whole.as_ref().unwrap_or(plain);
        let beside = at.beside(
            Patches {
                plain,
                whole,
                from: Some(&base),
            },
            answer.as_ref(),
            room,
            held.as_ref(),
        )?;
        let scope = match told.shown.since {
            Some(_) => Scope::Since,
            None => Scope::Whole,
        };
        Ok(ToRead {
            by_names: !beside.left.is_empty(),
            reading: Reading::of(&about, whole, &beside, printed),
            scope,
            look: Look {
                head: head.clone(),
                base,
                known: beside.known,
                parts: Vec::new(),
                words,
                given: None,
            },
            rests: held.is_some(),
        })
    }
}

impl Told {
    /// What stands before the diff, what it is for first.
    fn about(&self) -> String {
        format!(
            "{}{}\n",
            self.handed.as_deref().unwrap_or_default(),
            self.shown.about
        )
    }

    /// All of it.
    fn said(self) -> String {
        self.about() + &self.shown.diff
    }
}

impl DiffArgs {
    /// What `--since` prints, as its help says it.
    fn since_help() -> String {
        format!(
            "Only what changed since the head of your own last typed verdict on it, while your since-reads in a row stay at \
             most {SINCE_LINKS} and within {:.0}% of the whole patch; past that, or with no such verdict, the whole change \
             under a line that says why",
            SINCE_SHARE * 100.0
        )
    }

    /// `pull` as its reader reads it behind `said`: only what is new to them, where they have the earlier `look`; else all of
    /// it by `wanted`, or what changed since their last verdict where that is enough. `behind` says how much one command
    /// prints, and the bytes of what follows; `reader` gets the code around it as they read it.
    pub(crate) fn to_read(
        place: &crate::Company<'_>,
        pull: PullRequest,
        (said, wanted): (&str, Scope),
        behind: (Printed, usize),
        (reader, look): (Reader<'_>, Option<&Look>),
    ) -> Result<ToRead, Refusal> {
        let asked = DiffArgs {
            change: ChangeName::PullRequest(pull.reference.clone()),
            clone: place.folder().to_owned(),
            since: look.is_none() && wanted == Scope::Since,
            on_behalf: None,
        };
        asked.reading(place, pull, (said, look), (behind, reader))
    }

    /// `pull` as [`Asked::reading`] gives it.
    fn reading(
        &self,
        place: &crate::Company<'_>,
        pull: PullRequest,
        (said, look): (&str, Option<&Look>),
        ((printed, taken), reader): ((Printed, usize), Reader<'_>),
    ) -> Result<ToRead, Refusal> {
        let cwd = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let state = place.state_dir()?;
        let linted = |pull: &PullRequest| {
            let rules = place.lint_rules()?;
            let linted = place.linted_outside(pull)?;
            Ok(linted.map(|linted| linted.to_post(&rules)))
        };
        let github = place.github()?.with_reserve();
        let source = Source::github(place.build().fetches_as());
        let runs = Runs::home(&place.records_home()?)?;
        let followed = InClone::of(place, &pull.reference.repo, &cwd.join(&self.clone));
        let length = place.build().review_length()?;
        let room = Room {
            length,
            callers: reader.steps(length.callers_whole()),
            taken: taken + said.len(),
        };
        let asked = self.asked(
            (&place.showing()?, pull),
            (&github, &source),
            (&cwd, &state, linted, &runs),
            Some(HasWords {
                marks: look.map_or(&BTreeSet::new(), |look| &look.words),
                room: ToldOnce::room(printed),
            }),
        )?;
        asked.reading(said, followed, (printed, room, reader), look)
    }

    /// What was named; a number whose change has a pull request stands for that one.
    fn found(&self, co: &Company<'_, ReadStore>) -> Result<Found, Refusal> {
        let subject = match &self.change {
            ChangeName::PullRequest(pr) => return Ok(Found::Request(pr.clone())),
            number @ ChangeName::Number(_) => number.subject(),
        };
        let listing = co.store.tasks()?;
        let found = listing.iter().find_map(|task| {
            let branch = task.unshown(&subject).map(Change::from).map(Found::Branch);
            branch.or_else(|| task.link_of(&subject).map(Found::Request))
        });
        found.ok_or_else(|| Refusal::new(format!("{subject} is no change of any task.")))
    }

    /// What is asked of `change`, which is `whole` in `clone`.
    fn ask<'a>(
        &'a self,
        change: &'a Change,
        clone: &'a Checkout,
        whole: &'a Whole,
    ) -> DiffAsk<'a> {
        DiffAsk {
            change,
            clone,
            whole,
            since: self.since,
            on_behalf: self.on_behalf.as_deref(),
        }
    }

    /// `change` as it reads in `clone`.
    fn read(
        &self,
        co: &Company<'_, ReadStore>,
        (change, clone): (&Change, &Checkout),
        runs: &Runs,
        to: HasWords<'_>,
    ) -> Result<Told, Refusal> {
        let whole = Whole::of(change, clone)?;
        let asked = self.ask(change, clone, &whole);
        let shown = co.diff(&asked)?;
        // The change is read all the same where what it is for does not read.
        let handed = co.handed(&asked, to).unwrap_or_else(|why| {
            Some(Handed {
                text: format!("what this change is for did not read: {why}\n"),
                words: BTreeSet::new(),
            })
        });
        let (handed, words) = handed.map(|handed| (handed.text, handed.words)).unzip();
        let checked = Files::made(clone.path(), &change.head, SystemClock.now())
            .map_err(Refusal::of)
            .and_then(|since| Ok(runs.checks_told(&change.repo, &change.head, since)?));
        let handed = match (handed, checked) {
            (Some(handed), Ok(Some(checks))) => Some(handed + &checks),
            (Some(handed), Err(why)) => Some(format!(
                "{handed}the checks of its push did not read: {why}\n"
            )),
            (handed, _) => handed,
        };
        // Whoever reads only what is new had them with the whole.
        let handed = handed.map(|handed| match self.since {
            true => handed,
            false => handed + &whole.history(clone),
        });
        Ok(Told {
            shown,
            start: whole.start().map_err(Refusal::of)?,
            handed,
            words: words.unwrap_or_default(),
            whole: None,
        })
    }

    /// A PR link or a change's number; a push is sent to the command that prints its change.
    fn named(text: &str) -> Result<ChangeName, String> {
        match text.parse::<Subject>() {
            Ok(Subject::Push(push)) => Err(format!(
                "{push} has no pull request: `co pr push {push} --sha <commit> --from <clone>` without --seen prints its \
                 change, its commits and what it lacks, with the digest its pusher sees."
            )),
            _ => text.parse().map_err(|e: SubjectError| e.to_string()),
        }
    }

    /// The change of `pull` with what stands beside it, as [`DiffArgs::diff`] takes the rest. `for_review`, which says what
    /// its reader has of the owner's words, its patches with each changed function whole come too.
    fn asked(
        &self,
        (co, pull): (&Company<'_, ReadStore>, PullRequest),
        (github, source): (&impl GitHub, &Source),
        (cwd, state, linted, runs): (
            &Path,
            &Path,
            impl FnOnce(&PullRequest) -> Result<Option<String>, Refusal>,
            &Runs,
        ),
        for_review: Option<HasWords<'_>>,
    ) -> Result<Asked, Refusal> {
        let pr = pull.reference.clone();
        let commits: Vec<&Sha> =
            [&pull.head_sha].into_iter().chain(&pull.base_sha).collect();
        let kept = StateCopies::of(state.to_owned()).read_by(&pr.repo);
        let kept = kept.map(Checkout::at);
        let clone = Checkout::at(cwd.join(&self.clone));
        let clone = AtHand::anywhere(clone, kept, source, &pr.repo, &commits)
            .map_err(|why| {
                Refusal::new(format!(
                    "GitHub did not hand over the commits of {pr}: {why}\nask again: `co pr diff {pr}`"
                ))
            })?
            .marked_for(github, &pr.repo, (&pull.base, pull.base_sha.as_ref()));
        let is_ours = pull.author.opened_by_us();
        let lints = match linted(&pull) {
            Ok(Some(says)) => says,
            // The author of one of ours hears it from its link.
            Ok(None) | Err(_) if is_ours => String::new(),
            Ok(None) => {
                "the lints did not read this request: its base is not known\n".to_owned()
            }
            Err(why) => format!("the lints did not read this request: {why}\n"),
        };
        let change = Change::try_from(&pull)?;
        let to = for_review.unwrap_or(HasWords::NOTHING);
        let mut told = self.read(co, (&change, clone.checkout()), runs, to)?;
        told.shown.diff.push_str(&lints);
        if for_review.is_some() {
            let by_function = clone.checkout().clone().by_function();
            let whole = Whole::of(&change, &by_function)?;
            let shown = co.diff(&self.ask(&change, &by_function, &whole))?;
            told.whole = Some(shown.diff + &lints);
        }
        Ok(Asked { pull, clone, told })
    }

    /// The PR's change as `co pr diff` prints it, the PR read from `github` in the folder `cwd` and its commits, where that
    /// lacks one, from `source`, beside the daemon's copy in `state` where the folder is no clone of its repository. Behind
    /// that of a request from outside stands what `linted` tells of it, since its author is not asked; one that our own login
    /// opened may be of a fork, which `linted` knows. At the end stand the questions its reader answers with a verdict,
    /// recorded in what `acting` gives, or why they were not put: the change is read all the same.
    pub fn diff<'c>(
        self,
        (co, pr): (&Company<'_, ReadStore>, &PullRequestRef),
        acting: impl FnOnce() -> Result<Company<'c>, Refusal>,
        (github, source, followed): (&impl GitHub, &Source, Option<InClone>),
        (cwd, state, linted, runs): (
            &Path,
            &Path,
            impl FnOnce(&PullRequest) -> Result<Option<String>, Refusal>,
            &Runs,
        ),
    ) -> Result<String, Refusal> {
        let pull = github.pull_request(Some(&pr.to_string()), None, cwd)?;
        let Asked { pull, clone, told } = self.asked(
            (co, pull),
            (github, source),
            (cwd, state, linted, runs),
            None,
        )?;
        let change = told.said();
        let followed = followed.map(|one| one.over(clone.checkout(), &pull));
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |one| one);
        let put = acting().and_then(|co| {
            Ok(co.ask_reader(github, &pull, callers, self.on_behalf.as_deref())?)
        });
        Ok(match put {
            Ok(None) => change,
            // Whoever sees the top of a long change alone knows of them too.
            Ok(Some(questions)) => {
                format!(
                    "read the end of this before your verdict: what to look at, and the questions it answers\n{change}\n{questions}"
                )
            }
            Err(why) => {
                format!("{change}\nthe questions of your role were not put: {why}\n")
            }
        })
    }
}
