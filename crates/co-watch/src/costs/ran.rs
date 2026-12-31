//! How long each command ran and whether it did its work: a line that the command itself adds as it ends, which the
//! daemon takes up.

use std::{
    collections::BTreeMap,
    fs,
    io::{
        self,
        Read as _,
    },
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Home,
    IfThere as _,
    daemon::StoreId,
};
use co_sys::{
    OwnFolder as _,
    PlainFolder,
};

use super::FOLDER;

/// The commands' lines.
const LINES: &str = "commands.log";
/// Those of the last look. A command that had the file open may still have added to it, so it is read at the next one.
const TAKEN: &str = "commands.taken";
/// The last word of a line whose command did not do its work.
const REFUSED: &str = "refused";
/// How many bytes of the lines one look reads. What a command wrote past them is not counted.
const MOST: u64 = 4 * 1024 * 1024;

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
    /// The folder of what co keeps, which no member's command changes.
    state: PathBuf,
    /// Where in it the times lie, in the folder of what members' commands keep.
    part: PathBuf,
}

impl Ran {
    /// Those of the commands of the company whose store is `id`, under `home`: in its members' folder, since a member's
    /// command writes there.
    pub fn of(home: &Home, id: &StoreId) -> Ran {
        let (state, members) = (home.state(), home.members_dir(id));
        // A look refuses a part that is a whole path.
        let part = members
            .strip_prefix(&state)
            .unwrap_or(&members)
            .join(FOLDER);
        Ran { state, part }
    }

    /// Makes the folder, from when on commands add to it. What a member's command laid in its place is no error of the duty.
    pub(crate) fn open(&self) {
        if let Err(error) = self.folder().make_own() {
            tracing::warn!(%error, "costs: the folder of the commands' times is not made");
        }
    }

    fn folder(&self) -> PathBuf {
        self.state.join(&self.part)
    }

    /// Removes the lines in `folder`, which no command adds to any more.
    pub(crate) fn clear(folder: &Path) -> io::Result<()> {
        for lines in [LINES, TAKEN] {
            fs::remove_file(folder.join(lines)).if_there()?;
        }
        Ok(())
    }

    /// Adds that `command` of the program `version` ran for `time`, and whether it ended `well`. Without a daemon that made
    /// the folder nothing is added. No link is followed there, and no pipe waited on.
    pub fn note(
        &self,
        version: &str,
        command: &str,
        time: Duration,
        well: bool,
    ) -> io::Result<()> {
        let Some(folder) = PlainFolder::below(&self.state, &self.part).if_there()? else {
            return Ok(());
        };
        let mut line = format!("{version}\t{command}\t{}", time.as_millis());
        if !well {
            line.extend(["\t", REFUSED]);
        }
        line.push('\n');
        // One write, so that two commands that end at once leave two lines.
        folder.append(LINES.as_ref(), line.as_bytes())
    }

    /// The times of the commands of `version` that ended before the last look. Any member's command may write there, so what
    /// does not read is passed over, and no error of it reaches the duty.
    pub(crate) fn take(&self, version: &str) -> Times {
        self.looked(version).unwrap_or_else(|error| {
            tracing::warn!(%error, "costs: the commands' times are not counted");
            Times::default()
        })
    }

    fn looked(&self, version: &str) -> io::Result<Times> {
        let Some(folder) = PlainFolder::below(&self.state, &self.part).if_there()? else {
            return Ok(Times::default());
        };
        for name in [LINES, TAKEN] {
            // Only a folder has no time here, and no file is renamed onto one.
            if let Some(None) = folder.written(name.as_ref()).if_there()? {
                self.folder().join(name).remove_own()?;
            }
        }
        let text = Ran::text(&folder).unwrap_or_else(|error| {
            tracing::warn!(%error, "costs: the commands' times of the last look do not read");
            String::new()
        });
        // Before a line is counted, so that none is counted twice where this fails. The old ones go first: a rename onto a
        // second name of the same file leaves both.
        folder.remove(TAKEN.as_ref()).if_there()?;
        folder.rename(LINES.as_ref(), TAKEN.as_ref()).if_there()?;
        Ok(Times::of(&text, version))
    }

    /// The lines of the last look, as far as [`MOST`]; none where no regular file has them, or one with a second name, whose
    /// lines another look may read.
    fn text(folder: &PlainFolder) -> io::Result<String> {
        let Some(file) = folder.open_plain(TAKEN.as_ref()).if_there()?.flatten() else {
            return Ok(String::new());
        };
        if file.metadata()?.nlink() > 1 {
            return Ok(String::new());
        }
        let mut text = Vec::new();
        file.take(MOST).read_to_end(&mut text)?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }
}

impl Times {
    /// Those that the lines of `text` tell of `version`. A line without its end was cut, its time as well.
    fn of(text: &str, version: &str) -> Times {
        let mut times = Times::default();
        let whole = text
            .split_inclusive('\n')
            .filter_map(|line| line.strip_suffix('\n'));
        for line in whole {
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
        times
    }
}
