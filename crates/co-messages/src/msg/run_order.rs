//! The answer to `order.run`: a manager has a workflow run started again or stopped. The daemon reads the run first,
//! acts as the App alone, writes the order down before its start, and answers with what GitHub showed.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::answer::{Answer, Asking};
use crate::members::Staff;
use crate::messages::record::{MessageId, OrderStarted};
use crate::msg::order::{OnRun, RunOrder, RunOrderRoute};
use crate::send::Sending;
use co_core::{Account, Acts, Conclusion, Doer, Kind, Refusal, Repo, RunRef};
use co_github::{Act, Acting, ActionsRun, AskAgain, Gh, RunStatus, Seen};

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
    /// The workflows that deploy, by repository and file name, whose runs no order touches.
    pub deploys: BTreeSet<(Repo, String)>,
    /// How GitHub is asked again for an end it doesn't show yet.
    pub again: AskAgain,
}

/// What GitHub shows of an ordered act, as the order reads it.
trait OrderSeen {
    /// Whether GitHub took the act, or refused it: then the order ends. A run started again ends it while it runs.
    fn ends_order(&self) -> bool;
}

impl OrderSeen for Seen {
    fn ends_order(&self) -> bool {
        match self {
            Seen::Done { .. } | Seen::Runs { .. } | Seen::NotDone { .. } | Seen::Unknown { until: None, .. } => true,
            Seen::Waits { .. } | Seen::Unknown { until: Some(_), .. } => false,
        }
    }
}

impl RunOrders {
    /// The run `order` is about: the one the message it answers names, which a link of its own may only repeat.
    fn run(&self, asking: &Asking, order: &RunOrder) -> Result<RunRef, Refusal> {
        let Some(re) = order.re else {
            return order
                .run
                .clone()
                .ok_or_else(|| Refusal::new("an order names a run by its link, or answers a message with --re"));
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
            (Some(_), Some(_)) => return Err(Refusal::new(format!("{re} names several runs: name one by its link"))),
        };
        match &order.run {
            Some(given) if *given != run => Err(Refusal::new(format!("{re} asks for {run}, not for {given}"))),
            _ => Ok(run),
        }
    }

    /// Why `now` takes order `does`: a run of another's code, one that waits for a person, one that deploys, or a start
    /// again of one whose inputs GitHub doesn't tell again.
    fn refuses(&self, run: &RunRef, now: &ActionsRun, does: OnRun) -> Option<String> {
        let file = now.workflow();
        let deploys = self.deploys.contains(&(run.repo.clone(), file.to_owned()));
        if !now.head_repo.eq_ignore_ascii_case(&run.repo.to_string()) {
            Some(format!("{run} runs code of {}, another repository", now.head_repo))
        } else if now.conclusion == Some(Conclusion::ActionRequired) {
            Some(format!("{run} waits for a person's approval of its first run"))
        } else if now.status == RunStatus::Waiting {
            Some(format!("{run} waits for an environment's approval"))
        } else if deploys {
            Some(format!("{run} is of {file}, which deploys: its owner starts it"))
        } else if does == OnRun::Again && now.event.hides_inputs() {
            Some(format!(
                "{run} was started by hand or by a program, with inputs GitHub doesn't tell again"
            ))
        } else {
            None
        }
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
    fn start(&self, asking: &Asking, act: &Act, doer: &Doer, re: Option<MessageId>) -> Result<Seen, Refusal> {
        let before = self.acting.before(act, doer, false).map_err(Refusal::of)?;
        let n = self
            .sending
            .starts_order(asking.name.as_str(), act.clone(), before.clone(), re)?;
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
        if !self.staff.reach()?.directory.is_manager(asking.member.as_str()) {
            return Err(Refusal::new("only a manager orders a run started again or stopped"));
        }
        let run = self.run(asking, &order)?;
        let doer = self.acts.of_member(Kind::Apply, &run.repo);
        if *doer != Doer::Account(Account::App) {
            return Err(Refusal::new(format!(
                "a run of {} is started as {doer}, not as the App: an order acts as the App alone",
                run.repo
            )));
        }
        let now = self.github.run(&run).map_err(Refusal::of)?;
        if let Some(why) = self.refuses(&run, &now, order.does) {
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
