//! The proof: each step of the way, how long it took, and what it leaves.

use std::{
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    time::Instant,
};

use crate::{
    interrupt::Interrupt,
    stranger::Stranger,
};

/// The folders that co makes in the user's home.
const KEPT: [&str; 2] = [".cache/co", ".local/state/co"];

/// How the way is gone.
#[derive(Clone, Debug)]
pub struct Proof {
    /// The rules of the sandbox.
    pub profile: PathBuf,
    /// The user's home, as co finds it whatever `$HOME` says, without a symbolic link.
    pub user: PathBuf,
    /// Where a stranger's commands are found.
    pub path: OsString,
    /// How many seconds a merge without the reviewer's verdict is tried for.
    pub refused: u32,
    /// The summary of a GitHub job, which gets each step too.
    pub summary: Option<PathBuf>,
    /// What ends it before its last step.
    pub interrupt: Interrupt,
}

impl Proof {
    /// Goes every step with `program`, up to the first that fails, and says whether the change is on the main branch. What it says goes to
    /// `out`.
    pub fn goes(&self, program: &Path, out: &mut dyn Write) -> io::Result<bool> {
        let kept = KEPT.map(|folder| self.user.join(folder));
        let there = kept.iter().filter(|folder| folder.exists());
        let there: Vec<_> = there.map(|folder| folder.display().to_string()).collect();
        if !there.is_empty() {
            let there = there.join(" and ");
            self.tell(
                &format!("- **not begun:** this user has a company already, in {there}"),
                out,
            )?;
            return Ok(false);
        }
        for above in kept.iter().filter_map(|folder| folder.parent()) {
            fs::create_dir_all(above)?;
        }
        // `co init` makes a company below the user's home alone. The folder goes as far as it can be removed.
        let home = tempfile::Builder::new()
            .prefix("stranger-")
            .tempdir_in(&self.user)?;
        let mut stranger = Stranger::new(self, home.path(), program)?;
        let gone = self.steps(&mut stranger, out);
        let ended = stranger.end();
        for folder in kept {
            // What a step made there; none may be.
            fs::remove_dir_all(folder).ok();
        }
        ended.and(gone)
    }

    fn steps<'p>(
        &'p self,
        stranger: &mut Stranger<'p>,
        out: &mut dyn Write,
    ) -> io::Result<bool> {
        let began = Instant::now();
        let minutes = || began.elapsed().as_secs_f64() / 60.0;
        for (name, step) in Stranger::STEPS {
            let since = Instant::now();
            match step(stranger) {
                Ok(said) if said.is_empty() => {}
                Ok(said) => writeln!(out, "{said}")?,
                Err(why) => {
                    self.tell(
                        &format!("- **stopped after {:.1} minutes:** {name}", minutes()),
                        out,
                    )?;
                    writeln!(out, "{why}\n{}", stranger.logs())?;
                    return Ok(false);
                }
            }
            self.tell(
                &format!("- {name}: {:.1} s", since.elapsed().as_secs_f64()),
                out,
            )?;
        }
        self.tell(
            &format!(
                "- **from an empty folder to a merged change:** {:.1} minutes",
                minutes()
            ),
            out,
        )?;
        Ok(true)
    }

    /// Prints `line`, in the job's summary too.
    fn tell(&self, line: &str, out: &mut dyn Write) -> io::Result<()> {
        writeln!(out, "{line}")?;
        match &self.summary {
            Some(summary) => writeln!(
                File::options().append(true).create(true).open(summary)?,
                "{line}"
            ),
            None => Ok(()),
        }
    }
}
