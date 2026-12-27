//! How long each command ran and whether it did its work: a line that the command itself adds as it ends, which the
//! daemon takes up.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Home,
    IfThere as _,
};

use super::FOLDER;

/// The commands' lines.
const LINES: &str = "commands.log";
/// Those of the last look. A command that had the file open may still have added to it, so it is read at the next one.
const TAKEN: &str = "commands.taken";
/// The last word of a line whose command did not do its work.
const REFUSED: &str = "refused";

/// The times in milliseconds of the commands that ran, by command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Times {
    /// Of the runs that ended well.
    pub(crate) done: BTreeMap<String, Vec<u32>>,
    /// Of the others: a refused run ends long before one that does its work.
    pub(crate) refused: BTreeMap<String, Vec<u32>>,
}

/// Where the commands' times are.
#[derive(Clone, Debug)]
pub struct Ran {
    folder: PathBuf,
}

impl Ran {
    /// Those of the commands under `home`.
    pub fn of(home: &Home) -> Ran {
        Ran {
            folder: home.state().join(FOLDER),
        }
    }

    /// Adds that `command` of the program `version` ran for `time`, and whether it ended `well`. Without a daemon that made
    /// the folder nothing is added.
    pub fn note(
        &self,
        version: &str,
        command: &str,
        time: Duration,
        well: bool,
    ) -> io::Result<()> {
        let lines = OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.folder.join(LINES))
            .if_there()?;
        let Some(mut lines) = lines else {
            return Ok(())
        };
        let mut line = format!("{version}\t{command}\t{}", time.as_millis());
        if !well {
            line.extend(["\t", REFUSED]);
        }
        line.push('\n');
        // One write, so that two commands that end at once leave two lines.
        lines.write_all(line.as_bytes())
    }

    /// The times of the commands of `version` that ended before the last look.
    pub(crate) fn take(&self, version: &str) -> io::Result<Times> {
        let taken = self.folder.join(TAKEN);
        let text = fs::read_to_string(&taken).if_there()?.unwrap_or_default();
        let mut times = Times::default();
        for line in text.lines() {
            let mut parts = line.split('\t');
            if let (Some(of), Some(command), Some(time)) =
                (parts.next(), parts.next(), parts.next())
                && of == version
                && let Ok(time) = time.parse()
            {
                let ended = match parts.next() {
                    Some(REFUSED) => &mut times.refused,
                    _ => &mut times.done,
                };
                ended.entry(command.to_owned()).or_default().push(time);
            }
        }
        match fs::rename(self.folder.join(LINES), &taken).if_there()? {
            Some(()) => {}
            None => drop(fs::remove_file(&taken).if_there()?),
        }
        Ok(times)
    }
}
