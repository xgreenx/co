//! The disk clean-up duty: under a mark of the settings it frees the disk without a press, and tells the manager what
//! went.

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    MANAGER,
    Refusal,
};
use co_disk::{
    CameTo,
    FreesItself,
    KindName,
    Ran,
};
use co_messages::messages::record::Wake;
use co_sys::Bytes;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    diskspace::Disk,
    duty::{
        Duty,
        Tell,
    },
};

/// How long after a pass the next one looks.
const EVERY: Duration = Duration::from_secs(300);
/// How long after a run began the next one may: a run reads every folder that could go, and what it left stays used.
const REST: SignedDuration = SignedDuration::from_hours(1);

/// The clean-up duty over `disk`.
pub struct DiskClean<D> {
    /// The disk.
    pub disk: D,
    /// What frees it.
    pub frees: Arc<dyn FreesItself>,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskCleanTold {
    /// When the run began whose end nobody heard of yet.
    #[serde(default)]
    pub began: Option<At>,
    /// When the last run began.
    #[serde(default)]
    pub last: Option<At>,
    /// Why the last run stopped, where it did.
    #[serde(default)]
    pub failed: Option<String>,
}

/// Why a pass failed.
#[derive(Debug, thiserror::Error)]
pub enum CleanError {
    /// The disk did not say how much is free.
    #[error("the disk's free space is not read: {0}")]
    Disk(#[from] io::Error),
    /// The settings or the runs' log did not read.
    #[error(transparent)]
    Refused(#[from] Refusal),
}

impl<D: Disk> Duty for DiskClean<D> {
    const NAME: &'static str = "disk-clean";
    const EVERY: Duration = EVERY;

    type Told = DiskCleanTold;
    type Error = CleanError;

    fn pass(
        &mut self,
        told: &mut DiskCleanTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CleanError> {
        if let Some(began) = told.began {
            return Ok(self.ended(told, began)?.into_iter().collect());
        }
        let rests = |last: At| now.duration_since(last.into()) < REST;
        if told.last.is_some_and(rests) {
            return Ok(Vec::new());
        }
        if let Some(below) = self.frees.below()?
            && self.disk.free()? < below
        {
            told.began = self.frees.begin()?;
            told.last = told.began.or(told.last);
        }
        Ok(Vec::new())
    }
}

impl<D: Disk> DiskClean<D> {
    /// What the manager hears of the run that began at `began`; none while it goes on, and for one that found nothing.
    fn ended(
        &self,
        told: &mut DiskCleanTold,
        began: At,
    ) -> Result<Option<Tell>, CleanError> {
        let came_to = self.frees.came_to(began)?;
        if came_to == CameTo::GoesOn {
            return Ok(None);
        }
        told.began = None;
        let before = told.failed.take();
        let text = match came_to {
            CameTo::GoesOn | CameTo::Nothing => None,
            CameTo::Went(ran) => Some(DiskClean::<D>::freed(&ran)),
            CameTo::Failed(why) => {
                told.failed = Some(why.clone());
                (before.as_ref() != Some(&why)).then(|| {
                    format!("**The disk is short of room, and co could not free it by itself:** {why}.")
                })
            }
        };
        Ok(text.map(|text| Tell::notice(MANAGER, text, Wake::Ride)))
    }

    /// The line on what went in `ran`.
    fn freed(ran: &Ran) -> String {
        let bytes = ran.went.iter().map(|gone| gone.bytes).sum();
        let kinds: Vec<String> = ran
            .went
            .iter()
            .map(|gone| {
                let kind = match gone.kind {
                    KindName::Builds => "build folders",
                    KindName::Caches => "caches",
                    KindName::Packages => "folders of installed packages",
                    KindName::Images => "Docker images",
                };
                format!("{} {kind} ({})", gone.things, Bytes(gone.bytes))
            })
            .collect();
        let end = match ran.free_after {
            Some(free) => format!("{} are free now.", Bytes(free)),
            None => "The run was cut off before its end.".to_owned(),
        };
        format!(
            "**co freed {} of the disk by itself, which had {} left:** {}. {end}",
            Bytes(bytes),
            Bytes(ran.free_before),
            kinds.join(", ")
        )
    }
}
