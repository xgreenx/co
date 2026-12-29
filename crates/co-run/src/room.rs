//! The room that the build output of a copy leaves on the disk. Cargo removes none of it, so it goes whole: at its
//! limit, or while the disk is short of room. The next run builds it again.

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
    slice,
};

use co_core::IfThere as _;
use co_sys::{
    Bytes,
    FreeSpace as _,
    Size,
};
use serde::Deserialize;

use crate::lanes::Lane;

/// How much of the disk the copies leave free, and when the output at each place goes.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Room {
    /// With fewer GB free no run over a copy starts.
    #[serde(default)]
    least_gb: u64,
    /// The first place of the main lane.
    #[serde(default)]
    main: Limits,
    /// Each run of the main lane beside that one.
    #[serde(default)]
    beside: Limits,
    /// The lane of the short runs.
    #[serde(default)]
    short: Limits,
}

/// When the build output at one place goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    /// From this many GB of output on; never for its size without it.
    most_gb: Option<u64>,
    /// With fewer GB free on the disk, and always with fewer than a run needs to start.
    #[serde(default)]
    clear_under_gb: u64,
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
    least: u64,
    limits: Limits,
}

impl Room {
    /// The output in the folder `place`, of a run of `lane`, `beside` the first one there or not.
    pub(crate) fn output(&self, place: &Path, lane: Lane, beside: bool) -> Output {
        let limits = match lane {
            Lane::Short => self.short,
            Lane::Main | Lane::Away | Lane::Clippy if beside => self.beside,
            Lane::Main | Lane::Away | Lane::Clippy => self.main,
        };
        Output {
            place: place.to_owned(),
            once: false,
            least: self.least_gb,
            limits,
        }
    }
}

impl Output {
    /// The same for one run alone.
    pub(crate) fn for_one_run(mut self) -> Output {
        self.once = true;
        self
    }

    /// Its folder, cargo's `target-dir`.
    pub(crate) fn folder(&self) -> PathBuf {
        self.place.join("target")
    }

    /// Removes the output before a run where it is at its limit or the disk is short; refused where too little is free
    /// all the same.
    pub(crate) fn make_room(&self) -> Result<(), RoomError> {
        fs::create_dir_all(&self.place).map_err(RoomError::io(&self.place))?;
        let folder = self.folder();
        let held = match self.limits.most_gb {
            Some(_) => {
                Size::of(slice::from_ref(&folder)).map_err(RoomError::io(&folder))?
                    / Bytes::GB
            }
            None => 0,
        };
        if self.is_cleared()? || self.limits.most_gb.is_some_and(|most| held >= most) {
            self.clear()?;
        }
        let free = self.free()?;
        match free < self.least {
            true => Err(RoomError::Full {
                free,
                least: self.least,
            }),
            false => Ok(()),
        }
    }

    /// Removes the output after a run where the disk is short: the next run at this place may be hours away.
    pub(crate) fn give_back(&self) {
        let given = self
            .is_cleared()
            .and_then(|short| if short { self.clear() } else { Ok(()) });
        if let Err(error) = given {
            tracing::warn!(%error, "co run: the output of a run stays");
        }
    }

    fn free(&self) -> Result<u64, RoomError> {
        let free = self
            .place
            .free_space()
            .map_err(RoomError::io(&self.place))?;
        Ok(free / Bytes::GB)
    }

    /// Whether nothing of it stays.
    fn is_cleared(&self) -> Result<bool, RoomError> {
        Ok(self.once || self.free()? < self.least.max(self.limits.clear_under_gb))
    }

    fn clear(&self) -> Result<(), RoomError> {
        let folder = match self.once {
            true => self.place.clone(),
            false => self.folder(),
        };
        if fs::remove_dir_all(&folder)
            .if_there()
            .map_err(RoomError::io(&folder))?
            .is_some()
        {
            // The run's own log.
            let _ = writeln!(
                io::stdout(),
                "cleared the build output in {}",
                folder.display()
            );
        }
        fs::create_dir_all(&self.place).map_err(RoomError::io(&self.place))
    }
}
