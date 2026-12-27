//! The answer to `order.run`: a manager has a workflow run started again or stopped. The daemon reads the run first,
//! acts by the login that merges, writes the order down before its start, and answers with what GitHub showed.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    members::Staff,
    messages::record::{
        MessageId,
        OrderStarted,
    },
    msg::order::{
        OnRun,
        RunOrder,
        RunOrderRoute,
    },
    send::Sending,
};
use co_core::{
    Acts,
    Conclusion,
    Doer,
    Kind,
    Refusal,
    Repo,
    RunRef,
    Sha,
};
use co_github::{
    Act,
    Acting,
    ActionsRun,
    AskAgain,
    Gh,
    Mirrors,
    RunStatus,
    Seen,
};

/// The folder of the workflows, in which a start again looks for calls of another repository's workflows.
const WORKFLOWS: &[&str] = &[".github"];
/// The workflows and every action of the head, wherever a workflow takes it from, in which a start again looks for
/// GitHub's expressions that name who started the run.
const EXPRESSIONS: &[&str] = &[".github", ":(glob)**/*.yml", ":(glob)**/*.yaml"];
/// Every file of the run's head, in which a start again looks for the variable that names who started the run.
const TREE: &[&str] = &["."];
/// The field of GitHub's context that names who started a run's attempt, which a start again by another login changes.
const STARTER: &str = "triggering_actor";
/// The variable that gives a step's script the same name. It stands here in two pieces, so that this repository's own
/// files name it nowhere and its runs start again.
const STARTER_VARIABLE: &str = concat!("GITHUB_TRIGGERING", "_ACTOR");
/// The whole of GitHub's context handed on as JSON, from which a script reads the same name, as `git grep -i -E`
/// matches it.
const WHOLE_CONTEXT: &str = r"tojson[[:space:]]*\([[:space:]]*github[[:space:]]*\)";
/// A call of a reusable workflow of a repository named by its owner and name, as `git grep -E` matches it.
const CALLED: &str =
    r#"uses:[[:space:]]*['"]?[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/\.github/workflows/"#;

/// Workflows, each by its repository and file name.
pub type Workflows = BTreeSet<(Repo, String)>;

/// The daemon's answer to managers' orders on runs.
pub struct RunOrders {
    /// Writes the orders down.
    pub sending: Sending,
    /// Names the managers.
    pub staff: Arc<dyn Staff>,
    /// Reads the runs.
    pub github: Arc<Gh>,
    /// Starts the acts and reads what became of them.
    pub acting: Arc<dyn Acting + Send + Sync>,
    /// Who does each act.
    pub acts: Arc<Acts>,
    /// The workflows that deploy, by repository and file name, whose runs no order touches, as the company names them now;
    /// none where that does not read, and then no order touches any run.
    pub deploys: Arc<dyn Fn() -> Option<Workflows> + Send + Sync>,
    /// The workflows, by repository and file name, whose runs a stop ends, as the company names them now.
    pub stops: Arc<dyn Fn() -> Workflows + Send + Sync>,
    /// How GitHub is asked again for an end it doesn't show yet.
    pub again: AskAgain,
    /// The copies of the repositories, in which a start again reads the workflows at the run's head.
    pub copies: Mirrors,
}

/// What GitHub shows of an ordered act, as the order reads it.
trait OrderSeen {
    /// Whether GitHub took the act, or refused it: then the order ends. A run started again ends it while it runs.
    fn ends_order(&self) -> bool;
}

impl OrderSeen for Seen {
    fn ends_order(&self) -> bool {
        match self {
            Seen::Done { .. }
            | Seen::Runs { .. }
            | Seen::NotDone { .. }
            | Seen::Unknown { until: None, .. } => true,
            Seen::Waits { .. } | Seen::Unknown { until: Some(_), .. } => false,
        }
    }
}

impl RunOrders {
    /// The run `order` is about: the one the message it answers names, which a link of its own may only repeat.
    fn run(&self, asking: &Asking, order: &RunOrder) -> Result<RunRef, Refusal> {
        let Some(re) = order.re else {
            return order.run.clone().ok_or_else(|| {
                Refusal::new(
                    "an order names a run by its link, or answers a message with --re",
                )
            });
        };
        let line = self.sending.room.read(|mailroom| mailroom.line(re));
        let line = line.ok_or_else(|| Refusal::new(format!("{re} is no message")))?;
        let asked = line.message().map_err(Refusal::of)?;
        if !asked.to.iter().any(|to| to == asking.member.as_str()) {
            return Err(Refusal::new(format!("{re} was not sent to you")));
        }
        let named: BTreeSet<RunRef> = asked
            .text
            .split(|c: char| c.is_whitespace() || "()<>`*,;".contains(c))
            .filter_map(|word| word.trim_end_matches(['.', ':']).parse().ok())
            .collect();
        let mut named = named.into_iter();
        let run = match (named.next(), named.next()) {
            (Some(run), None) => run,
            (None, _) => return Err(Refusal::new(format!("{re} names no run"))),
            (Some(_), Some(_)) => {
                return Err(Refusal::new(format!(
                    "{re} names several runs: name one by its link"
                )))
            }
        };
        match &order.run {
            Some(given) if *given != run => Err(Refusal::new(format!(
                "{re} asks for {run}, not for {given}"
            ))),
            _ => Ok(run),
        }
    }

    /// Why `now` takes order `does`: a run of another's code, one that waits for a person, one that deploys, a stop of a
    /// workflow that `[[stops]]` doesn't name, or a start again of one whose inputs GitHub doesn't tell again.
    fn refuses(&self, run: &RunRef, now: &ActionsRun, does: OnRun) -> Option<String> {
        let file = now.workflow();
        let Some(deploys) = (self.deploys)() else {
            return Some(format!(
                "build/deploys.toml does not read, so nobody can tell whether {run} deploys: mend it first"
            ));
        };
        let deploys = deploys.contains(&(run.repo.clone(), file.to_owned()));
        if !now.head_repo.eq_ignore_ascii_case(&run.repo.to_string()) {
            Some(format!(
                "{run} runs code of {}, another repository",
                now.head_repo
            ))
        } else if now.conclusion == Some(Conclusion::ActionRequired) {
            Some(format!(
                "{run} waits for a person's approval of its first run"
            ))
        } else if now.status == RunStatus::Waiting {
            Some(format!("{run} waits for an environment's approval"))
        } else if deploys {
            Some(format!(
                "{run} is of {file}, which deploys: its owner starts it"
            ))
        } else if does == OnRun::Stop
            && !(self.stops)().contains(&(run.repo.clone(), file.to_owned()))
        {
            Some(format!(
                "{run} is of {file}, which `[[stops]]` in runs.toml doesn't name: its owner stops it"
            ))
        } else if does == OnRun::Again && now.event.hides_inputs() {
            Some(format!(
                "{run} was started by hand or by a program, with inputs GitHub doesn't tell again"
            ))
        } else {
            None
        }
    }

    /// Why a start again of `run` at `head` is refused: a workflow, action or script there names who started the run,
    /// which a start again by another login changes, a workflow or action hands on the whole context, or a workflow calls
    /// one of another repository, whose text is not read; or the files can't be read. A word search, so a script that builds the name
    /// or asks GitHub's API for it passes. A pull request's run takes its workflows from the merge with its base, whose
    /// own names go unseen.
    fn unread(&self, run: &RunRef, head: &Sha) -> Option<String> {
        let copy = self.copies.of(&run.repo);
        let found = copy.hold(&[head]).and_then(|()| {
            // Both in any case: expressions are read so, and so are a Windows runner's variables.
            let named = ["-l", "-i", "-E", "-e", STARTER, "-e", WHOLE_CONTEXT];
            let mut naming = copy.grep(head, EXPRESSIONS, &named)?;
            naming.extend(copy.grep(
                head,
                TREE,
                &["-l", "-i", "-F", "-e", STARTER_VARIABLE],
            )?);
            naming.sort();
            naming.dedup();
            let calls = copy.grep(head, WORKFLOWS, &["-h", "-o", "-E", "-e", CALLED])?;
            Ok((naming, calls))
        });
        let (naming, calls) = match found {
            Ok(found) => found,
            Err(error) => {
                return Some(format!(
                    "the workflows of {run} at {head} can't be read: {error}"
                ))
            }
        };
        if !naming.is_empty() {
            return Some(format!(
                "a workflow or script of {run} names who started the run, which a start again changes: {} at {head}; \
                 its owner starts it",
                naming.join(", ")
            ));
        }
        let elsewhere = |call: &String| {
            let called = call
                .trim_start_matches("uses:")
                .trim_start()
                .trim_start_matches(['\'', '"']);
            let mut parts = called.splitn(3, '/');
            let (owner, name) = (
                parts.next().unwrap_or_default(),
                parts.next().unwrap_or_default(),
            );
            !format!("{owner}/{name}").eq_ignore_ascii_case(run.repo.as_str())
        };
        calls.iter().find(|call| elsewhere(call)).map(|call| {
            format!("a workflow of {run} at {head} calls one of another repository, whose text is not read: `{call}`")
        })
    }

    /// Reads each order without an end, which a stop of the daemon leaves, and ends those GitHub took or refused by
    /// now: at the daemon's start, and before each order.
    pub fn settle(&self) {
        let open: Vec<OrderStarted> = self
            .sending
            .room
            .read(|mailroom| mailroom.open_orders().cloned().collect());
        for order in open {
            let Some(act) = &order.act else { continue };
            let seen = self.acting.seen(act, &order.before, None);
            if seen.ends_order()
                && let Err(error) = self.sending.order_ended(order.n, seen)
            {
                tracing::warn!(%error, n = order.n, "co daemon: an open order did not end");
            }
        }
    }

    /// Starts `act` as `doer`, ordered by `asking` in answer to `re`, and reads what became of it.
    fn start(
        &self,
        asking: &Asking,
        act: &Act,
        doer: &Doer,
        re: Option<MessageId>,
    ) -> Result<Seen, Refusal> {
        let before = self.acting.before(act, doer, false).map_err(Refusal::of)?;
        let n = self.sending.starts_order(
            asking.name.as_str(),
            act.clone(),
            before.clone(),
            re,
        )?;
        let mut seen = self.acting.start(act, doer, &before);
        if !seen.ends_order() {
            self.again.until(|| {
                seen = self.acting.seen(act, &before, None);
                seen.ends_order()
            });
        }
        if seen.ends_order() {
            self.sending.order_ended(n, seen.clone())?;
        }
        Ok(seen)
    }
}

impl Answer<RunOrderRoute> for Arc<RunOrders> {
    fn answer(&self, asking: &Asking, order: RunOrder) -> Result<Seen, Refusal> {
        if !self
            .staff
            .reach()?
            .directory
            .is_manager(asking.member.as_str())
        {
            return Err(Refusal::new(
                "only a manager orders a run started again or stopped",
            ));
        }
        let run = self.run(asking, &order)?;
        let doer = self.acts.of_member(Kind::Merge, &run.repo);
        if !matches!(doer, Doer::Account(_)) {
            return Err(Refusal::new(format!(
                "{} merges by {doer}: an order acts by an account alone",
                run.repo
            )));
        }
        if order.does == OnRun::Stop
            && !(self.stops)().iter().any(|(repo, _)| *repo == run.repo)
        {
            return Err(Refusal::new(format!(
                "a run of {} is stopped only where `[[stops]]` in runs.toml names its workflow",
                run.repo
            )));
        }
        let now = self.github.run(&run).map_err(Refusal::of)?;
        if let Some(why) = self.refuses(&run, &now, order.does) {
            return Err(Refusal::new(why));
        }
        if order.does == OnRun::Again
            && let Some(why) = self.unread(&run, &now.head_sha)
        {
            return Err(Refusal::new(why));
        }
        self.settle();
        let attempt = u32::try_from(now.attempt).unwrap_or(u32::MAX);
        let (head, run) = (now.head_sha, run);
        let act = match order.does {
            OnRun::Again => Act::Rerun { run, attempt, head },
            OnRun::Stop => Act::Cancel { run, attempt, head },
        };
        self.start(asking, &act, doer, order.re)
    }
}
