//! `disk.free`: the manager frees what a press of the owner's could, by the same run and without the press.

use std::{
    sync::{
        Arc,
        mpsc,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    MemberName,
    Refusal,
    daemon::Route,
};
use co_disk::{
    Kind,
    Ran,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    members::Staff,
    msg::press::routes::OwnersDisk as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Cause,
    DiskLooks,
    Going,
    Looks,
};

/// How long it waits for the looks and the runs before its own: each reads every folder that could go.
const TURN: Duration = Duration::from_secs(15 * 60);

/// `disk.free`: deletes what could go from the machine's disk, and answers once it is gone.
pub struct FreeRoute;

impl Route for FreeRoute {
    const NAME: &'static str = "disk.free";
    type Ask = Frees;
    /// What the run did.
    type Answer = Ran;
}

/// What is to go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frees {
    /// All that could.
    All,
    /// The one thing that a look lists under this name.
    One(String),
}

/// The disk as the manager frees it.
pub struct AskedDisk {
    /// The disk, the same one that the owner's press frees.
    pub looks: DiskLooks,
    /// Who the manager is.
    pub staff: Arc<dyn Staff>,
}

impl Answer<FreeRoute> for AskedDisk {
    fn answer(&self, asking: &Asking, frees: Frees) -> Result<Ran, Refusal> {
        let reach = self.staff.reach()?;
        if !reach.directory.is_manager(asking.member.as_str()) {
            return Err(Refusal::new("only the manager frees the disk"));
        }
        self.looks.free_for(&asking.name, &frees)
    }
}

impl DiskLooks {
    /// Deletes for `member` what a look that ends after this call lists of `frees`, and answers what went once it did.
    fn free_for(&self, member: &MemberName, frees: &Frees) -> Result<Ran, Refusal> {
        let looker = &self.0.looker;
        let stopped = || match looker.stopped(None) {
            true => Err(Refusal::new(
                "the owner stopped all work, so nothing is deleted",
            )),
            false => Ok(()),
        };
        stopped()?;
        self.measure()?;
        let deadline = Instant::now() + TURN;
        let looks = loop {
            let idle = looker
                .room
                .wait(deadline, |_| self.0.looks().is_idle().then_some(()));
            idle.ok_or_else(|| {
                Refusal::new("another look or run at the disk goes on for too long")
            })?;
            // A press may have begun one since.
            let looks = self.0.looks();
            if looks.is_idle() {
                break looks;
            }
        };
        stopped()?;
        let chosen = looks.listed(frees)?;
        let going = Going {
            began: looker.clock.now().into(),
            cause: Cause::Command,
        };
        let (tell, told) = mpsc::channel();
        let member = member.clone();
        self.runs(looks, going, move |looker| {
            let ran = looker
                .free(&chosen, None, Some(&member))
                .and_then(|()| looker.last_run());
            // Whoever asked may have gone; the log has it.
            let _ = tell.send(ran.clone());
            ran.map(drop)
        })?;
        let ran = told
            .recv()
            .map_err(|_| Refusal::new("the run broke off"))??;
        ran.ok_or_else(|| Refusal::new("the runs' log does not name the run"))
    }
}

impl Looks {
    /// Whether neither a look nor a run goes on.
    fn is_idle(&self) -> bool {
        !self.looking && self.freeing.is_none()
    }

    /// What the last look lists of `frees`; refused where that look failed, or the one thing stays or is not listed.
    fn listed(&self, frees: &Frees) -> Result<Vec<Kind>, Refusal> {
        if let Some(why) = &self.failed {
            return Err(Refusal::new(format!("the look at the disk failed: {why}")));
        }
        let found = self
            .last
            .as_ref()
            .ok_or_else(|| Refusal::new("no look at the disk ended yet"))?;
        if let Some(why) = &found.users_unknown {
            return Err(Refusal::new(format!(
                "nobody knows who uses what, so everything stays: {why}"
            )));
        }
        let goes = |name: &str| match frees {
            Frees::All => true,
            Frees::One(one) => one == name,
        };
        let kinds = found.kinds.iter().map(|kind| Kind {
            kind: kind.kind,
            goes: kind
                .goes
                .iter()
                .filter(|thing| goes(&thing.name))
                .cloned()
                .collect(),
            stays: Vec::new(),
        });
        let chosen: Vec<Kind> = kinds.filter(|kind| !kind.goes.is_empty()).collect();
        let Frees::One(one) = frees else {
            return Ok(chosen);
        };
        if !chosen.is_empty() {
            return Ok(chosen);
        }
        let mut stays = found.kinds.iter().flat_map(|kind| &kind.stays);
        Err(Refusal::new(match stays.find(|stay| stay.name == *one) {
            Some(stay) => format!("{one} stays: {}", stay.why),
            None => format!(
                "`co disk` lists no `{one}`, so nothing is deleted. Name an entry as it stands there"
            ),
        }))
    }
}
