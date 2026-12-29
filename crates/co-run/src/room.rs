//! The room that the build output of the copies leaves on the disk. No run removes any: it goes between the runs, the one
//! that was used longest ago first.

use std::{
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;
use co_sys::{
    Bytes,
    FreeSpace as _,
};
use serde::Deserialize;

/// With this many GB beyond what a run needs, output goes before a run is refused.
const BEYOND_GB: u64 = 5;

/// How much of the disk the copies leave free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Room {
    /// With fewer GB free no run over a copy starts.
    #[serde(default)]
    least_gb: u64,
}

/// Why a copy's output leaves no room for a run.
#[derive(Debug, thiserror::Error)]
pub enum RoomError {
    /// The disk has too little left.
    #[error("{free} GB free on the disk, and no run starts with fewer than {least}")]
    Full {
        /// The GB that are free.
        free: u64,
        /// The GB a run needs.
        least: u64,
    },
    /// The folder of the output, or its disk.
    #[error("{path}: {source}", path = .path.display())]
    Io {
        /// Where.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl RoomError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> RoomError {
        let path = path.to_owned();
        move |source| RoomError::Io { path, source }
    }
}

/// The build output of one place, which the run whose turn it is there has for itself.
#[derive(Debug)]
pub(crate) struct Output {
    /// The folder it stands in.
    place: PathBuf,
    /// Whether it serves one run alone: the whole folder is then emptied before that run and after it.
    once: bool,
}

impl Room {
    /// Whether the disk of `folder` holds less than a run needs, or than that and `BEYOND_GB` where none waits for it.
    pub(crate) fn is_short(self, folder: &Path, waits: bool) -> Result<bool, RoomError> {
        let wanted = match (self.least_gb, waits) {
            (0, _) => return Ok(false),
            (least, true) => least,
            (least, false) => least.saturating_add(BEYOND_GB),
        };
        Ok(Room::free(folder)? < wanted)
    }

    /// Refused where the disk of `folder` holds less than a run needs.
    pub(crate) fn has(self, folder: &Path) -> Result<(), RoomError> {
        let (free, least) = (Room::free(folder)?, self.least_gb);
        match free < least {
            true => Err(RoomError::Full { free, least }),
            false => Ok(()),
        }
    }

    fn free(folder: &Path) -> Result<u64, RoomError> {
        let free = folder.free_space().map_err(RoomError::io(folder))?;
        Ok(free / Bytes::GB)
    }
}

impl Output {
    /// That in the folder `place`.
    pub(crate) fn of(place: &Path) -> Output {
        Output {
            place: place.to_owned(),
            once: false,
        }
    }

    /// The same for one run alone.
    pub(crate) fn for_one_run(mut self) -> Output {
        self.once = true;
        self
    }

    /// Its folder, cargo's `target-dir`.
    pub(crate) fn folder(&self) -> PathBuf {
        self.place.join("target")
    }

    /// Makes its folder; what lies in that of one run alone goes.
    pub(crate) fn begin(&self) -> Result<(), RoomError> {
        self.end()?;
        fs::create_dir_all(&self.place).map_err(RoomError::io(&self.place))
    }

    /// Removes what one run alone left.
    pub(crate) fn end(&self) -> Result<(), RoomError> {
        if self.once
            && fs::remove_dir_all(&self.place)
                .if_there()
                .map_err(RoomError::io(&self.place))?
                .is_some()
        {
            // The run's own log.
            let _ = writeln!(
                io::stdout(),
                "cleared the build output in {}",
                self.place.display()
            );
            fs::create_dir_all(&self.place).map_err(RoomError::io(&self.place))?;
        }
        Ok(())
    }
}
