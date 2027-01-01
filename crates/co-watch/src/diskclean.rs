//! The disk clean-up duty: under a mark of the settings it frees the disk without a press, and tells the manager what
//! went, and the team leads too where that was not enough.

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
    ConfigError,
    MANAGER,
    Refusal,
};
use co_disk::{
    CameTo,
    FreesItself,
    Gone,
    KindName,
    Ran,
};
use co_messages::messages::record::Wake;
use co_run::Lanes;
use co_shown::PageFile;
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
    /// The settings, which say how much has to be free for a run of the queue.
    pub build: Build,
}

/// How far under the mark the disk was after a run, from the first that is told to the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Short {
    /// Under the mark at which a run begins.
    Mark,
    /// Under what a run of the queue needs too, so that none starts.
    Queue,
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
    /// What was told of a disk that is short after a run, until it was above the mark.
    #[serde(default)]
    pub short: Option<Short>,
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
    /// The settings of the queue did not read.
    #[error(transparent)]
    Lanes(#[from] ConfigError),
}

impl<D: Disk> Duty for DiskClean<D> {
    const NAME: &'static str = "disk-clean";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    type Told = DiskCleanTold;
    type Error = CleanError;

    fn pass(
        &mut self,
        told: &mut DiskCleanTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CleanError> {
        let below = self.frees.below()?;
        let free = self.disk.free()?;
        let below = below.filter(|below| free < *below);
        if below.is_none() {
            told.short = None;
        }
        if let Some(began) = told.began {
            return self.ended(told, began, (free, below));
        }
        // It fills up further between two runs too.
        let tells = match told.short {
            Some(_) => self.short(told, (free, below))?,
            None => Vec::new(),
        };
        let rests = |last: At| now.duration_since(last.into()) < REST;
        if told.last.is_some_and(rests) {
            return Ok(tells);
        }
        if below.is_some() {
            told.began = self.frees.begin()?;
            told.last = told.began.or(told.last);
        }
        Ok(tells)
    }
}

impl<D: Disk> DiskClean<D> {
    /// What is told of the run that began at `began`, on a disk as [`DiskClean::short`] takes it: nothing while it goes on,
    /// and for one that found nothing where room is left.
    fn ended(
        &self,
        told: &mut DiskCleanTold,
        began: At,
        disk: (u64, Option<u64>),
    ) -> Result<Vec<Tell>, CleanError> {
        let came_to = self.frees.came_to(began)?;
        if came_to == CameTo::GoesOn {
            return Ok(Vec::new());
        }
        let short = self.short(told, disk)?;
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
        let went = text.map(|text| Tell::notice(MANAGER, text, Wake::Ride));
        Ok(went.into_iter().chain(short).collect())
    }

    /// What the manager and the team leads hear of a disk with `free` bytes free, which is under the mark `below` after a
    /// run; nothing where they heard as much since it was above.
    fn short(
        &self,
        told: &mut DiskCleanTold,
        (free, below): (u64, Option<u64>),
    ) -> Result<Vec<Tell>, CleanError> {
        let Some(below) = below else {
            return Ok(Vec::new());
        };
        let lanes = Lanes::if_there(&self.build)?;
        let needs = lanes.and_then(|lanes| lanes.programs_need_gb());
        let needs = needs.filter(|needs| free / Bytes::GB < *needs);
        let now = match needs {
            Some(_) => Short::Queue,
            None => Short::Mark,
        };
        if told.short >= Some(now) {
            return Ok(Vec::new());
        }
        told.short = Some(now);
        let ways = self.ways();
        let left = match self.frees.by_press().as_deref() {
            None => format!(
                "What could go by {ways} is not known: the last look at the disk failed."
            ),
            Some([]) => format!("Nothing more could go by {ways}."),
            Some(left) => format!(
                "Another {} could go by {ways}: {}.",
                Bytes(left.iter().map(|gone| gone.bytes).sum()),
                DiskClean::<D>::kinds(left)
            ),
        };
        let stops = needs.map_or_else(String::new, |needs| {
            format!(" No run starts under {}.", Bytes(needs * Bytes::GB))
        });
        let text = format!(
            "**The disk stays short of room after co cleaned it by itself:** {} are free, and {} should be.{stops} {left}",
            Bytes(free),
            Bytes(below)
        );
        Ok(Tell::leads(&text).into())
    }

    /// What frees more than a run by itself: the manager's command, and the owner's button with the page's view it stands
    /// in, linked where the settings say where the page is. Settings of the page that don't read stop no clean-up.
    fn ways(&self) -> String {
        let address = PageFile::view(&self.build, "disk").unwrap_or_else(|error| {
            tracing::warn!(%error, "the page's address is not read");
            None
        });
        let view = address
            .map_or_else(|| "Disk".to_owned(), |address| format!("[Disk]({address})"));
        format!(
            "the manager's `co disk --free`, or the owner's button \"Delete these\" in the page's view {view}"
        )
    }

    /// `gone` in words, kind by kind.
    fn kinds(gone: &[Gone]) -> String {
        let kinds = gone.iter().map(|gone| {
            let kind = match gone.kind {
                KindName::Builds => "build folders",
                KindName::Caches => "caches",
                KindName::Packages => "folders of installed packages",
                KindName::Images => "Docker images",
                KindName::Folders => "finished folders",
            };
            format!("{} {kind} ({})", gone.things, Bytes(gone.bytes))
        });
        kinds.collect::<Vec<_>>().join(", ")
    }

    /// The line on what went in `ran`.
    fn freed(ran: &Ran) -> String {
        let bytes = ran.went.iter().map(|gone| gone.bytes).sum();
        let end = match ran.free_after {
            Some(free) => format!("{} are free now.", Bytes(free)),
            None => "The run was cut off before its end.".to_owned(),
        };
        let mut text = if ran.went.is_empty() {
            format!("**co freed nothing by itself.** {end}")
        } else {
            format!(
                "**co freed {} of the disk by itself, which had {} left:** {}. {end}",
                Bytes(bytes),
                Bytes(ran.free_before),
                DiskClean::<D>::kinds(&ran.went)
            )
        };
        if !ran.lost.is_empty() {
            let paths = ran.lost.iter().map(|path| path.display().to_string());
            text.push_str(" Missing folders in `keep`: ");
            text.push_str(&paths.collect::<Vec<_>>().join(", "));
            text.push('.');
        }
        text
    }
}
