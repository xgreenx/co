//! The programs that a `cargo build` of the queue makes. The next run may build over them, so each is kept beside the
//! run's output.

use std::{
    fs,
    io::{
        self,
        BufReader,
        ErrorKind,
        Read,
        Write as _,
    },
    os::unix::ffi::OsStrExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use cargo_metadata::Message;
use co_core::{
    At,
    IfThere as _,
    company::Settings,
};
use co_sys::{
    Bytes,
    FreeSpace as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    entry::Entry,
    runs::{
        Listed,
        Runs,
        RunsError,
        Seen,
    },
};

/// Has cargo name each program it made on its standard output, with the compiler's words on the other one.
pub(crate) const NAMED: &str = "--message-format=json-render-diagnostics";
/// The ending of the folder that holds a run's programs.
pub(crate) const KIND: &str = "programs";
/// The folder of the examples in it, as cargo has one: an example and a program may bear one name.
const EXAMPLES: &str = "examples";
/// How long a run's programs stay once it is over.
const STAY: SignedDuration = SignedDuration::from_hours(24);

/// How long they stay on a full disk too, so that whoever built one can start it.
const FRESH: SignedDuration = SignedDuration::from_hours(2);

impl Runs {
    /// The programs that run `id` built and that are still there.
    pub fn programs(&self, id: u64) -> Result<Vec<PathBuf>, RunsError> {
        let folder = self.file(id, KIND);
        let mut programs = Vec::new();
        for folder in [folder.join(EXAMPLES), folder] {
            let found = fs::read_dir(&folder)
                .if_there()
                .map_err(RunsError::io(&folder))?;
            for program in found.into_iter().flatten() {
                programs.push(program.map_err(RunsError::io(&folder))?.path());
            }
        }
        let notes: Vec<PathBuf> = programs
            .iter()
            .map(|program| Settings::made_note(program))
            .collect();
        programs.retain(|program| program.is_file() && !notes.contains(program));
        programs.sort();
        Ok(programs)
    }

    /// Reads what cargo says while it builds for `entry`, keeps each program as soon as it is made, and hands on every
    /// other line.
    pub(crate) fn keep_programs(&self, entry: &Entry, said: impl Read) {
        for message in Message::parse_stream(BufReader::new(said)) {
            let told = match message {
                Ok(Message::CompilerArtifact(made)) if !made.profile.test => {
                    let within = match made.target.is_example() {
                        true => EXAMPLES,
                        false => "",
                    };
                    made.executable.map_or(Ok(()), |program| {
                        self.keep(entry, program.as_std_path(), within)
                    })
                }
                Ok(Message::TextLine(line)) => writeln!(io::stdout(), "{line}")
                    .map_err(RunsError::io(&self.log(entry.id))),
                Ok(_) => Ok(()),
                // A line that is no text. Cargo ends with its reader, so the rest is read all the same.
                Err(source) if source.kind() == ErrorKind::InvalidData => {
                    Err(RunsError::io(&self.log(entry.id))(source))
                }
                Err(source) => {
                    return tracing::warn!(id = entry.id, %source, "co run: cargo's words do not read");
                }
            };
            if let Err(error) = told {
                tracing::warn!(id = entry.id, %error, "co run: what cargo said of a build is lost");
            }
        }
    }

    /// Keeps `program` for the run, in the folder `within` its programs, in the place of the one that its clone built before.
    fn keep(&self, entry: &Entry, program: &Path, within: &str) -> Result<(), RunsError> {
        let Some(name) = program.file_name() else {
            return Ok(());
        };
        self.make_room(entry, &Path::new(within).join(name))?;
        let folder = self.file(entry.id, KIND).join(within);
        fs::create_dir_all(&folder).map_err(RunsError::io(&folder))?;
        let kept = folder.join(name);
        // Where the disk can, this shares the bytes with cargo's own copy until cargo builds over that one.
        fs::copy(program, &kept).map_err(RunsError::io(&kept))?;
        let note = Settings::made_note(&kept);
        fs::write(&note, program.as_os_str().as_bytes()).map_err(RunsError::io(&note))
    }

    /// Removes what the clone of `entry` built before under `name`.
    fn make_room(&self, entry: &Entry, name: &Path) -> Result<(), RunsError> {
        for other in self
            .with_programs(&self.listed()?)
            .into_iter()
            .map(|other| other.entry)
            .filter(|other| other.id != entry.id)
        {
            if other.what.clone == entry.what.clone {
                let before = self.file(other.id, KIND).join(name);
                for before in [Settings::made_note(&before), before] {
                    fs::remove_file(&before)
                        .if_there()
                        .map_err(RunsError::io(&before))?;
                }
            }
        }
        Ok(())
    }

    /// Removes the programs of each run of `listed` that has been over for [`STAY`] at `now`.
    pub(crate) fn drop_old_programs(
        &self,
        listed: &Listed,
        now: At,
    ) -> Result<(), RunsError> {
        for (_, id) in self.programs_over(listed, now, STAY) {
            self.drop_programs(id)?;
        }
        Ok(())
    }

    /// Removes the programs of runs that have been over for [`FRESH`] at `now`, the oldest first, for as long as the disk is
    /// `short` of room.
    pub fn spare_programs(
        &self,
        now: At,
        short: impl Fn() -> Result<bool, RunsError>,
    ) -> Result<(), RunsError> {
        let mut over = self.programs_over(&self.listed()?, now, FRESH);
        over.sort_unstable();
        for (_, id) in over {
            if !short()? {
                break;
            }
            self.drop_programs(id)?;
        }
        Ok(())
    }

    /// The runs of `listed` whose programs are kept and that have been over for `long` at `now`, each with since when.
    fn programs_over(
        &self,
        listed: &Listed,
        now: At,
        long: SignedDuration,
    ) -> Vec<(Timestamp, u64)> {
        let runs = self.with_programs(listed).into_iter();
        runs.filter_map(|run| Some((run.over_since()?, run.entry.id)))
            .filter(|(since, _)| Timestamp::from(now).duration_since(*since) >= long)
            .collect()
    }

    /// Whether the disk has under `least` GB free.
    pub fn short_of(&self, least: u64) -> Result<bool, RunsError> {
        let folder = self.folder();
        let free = folder.free_space().map_err(RunsError::io(folder))?;
        Ok(free < least.saturating_mul(Bytes::GB))
    }

    /// The runs of `listed` whose programs are kept.
    fn with_programs(&self, listed: &Listed) -> Vec<Seen> {
        let mut runs = Vec::new();
        for &id in &listed.programs {
            match self.one(id) {
                Ok(seen) => runs.push(seen),
                Err(error) => {
                    tracing::warn!(id, %error, "co run: the programs of a run stay")
                }
            }
        }
        runs
    }

    /// Removes the programs of run `id`.
    pub(crate) fn drop_programs(&self, id: u64) -> Result<(), RunsError> {
        let folder = self.file(id, KIND);
        fs::remove_dir_all(&folder)
            .if_there()
            .map_err(RunsError::io(&folder))?;
        Ok(())
    }
}
