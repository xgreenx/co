//! `co tell`: a member's note to the owner, in the task's talk on the page.

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use co_core::attached::{Attached, FileName};
use co_core::{Refusal, TaskId, Told};
use co_messages::files::{Files, MOST, Stored};
use co_messages::queue::QueueCheck;

use crate::cmd::msg::{BodyFile, Print as _};
use crate::{Checked, Command, Context};

/// Tell the owner what happened in a task you work on: a step that ended, a result with its numbers, a choice made
/// without them, a changed plan. It stands in the task's talk on their page. It asks nothing: a question is `co ask`.
#[derive(Debug, Args)]
pub struct TellArgs {
    /// The task.
    pub task: TaskId,
    /// The note; - reads standard input.
    #[arg(long)]
    pub body_file: BodyFile,
    /// A picture, a PDF or another file that goes with it; once for each.
    #[arg(long = "file")]
    pub files: Vec<PathBuf>,
}

impl TellArgs {
    /// Each file as `kept` holds it from now on. One that no note names in the end goes after a day.
    fn attached(&self, kept: &Files) -> Result<Vec<Attached>, Refusal> {
        if self.files.len() > MOST {
            return Err(Refusal::new(format!("at most {MOST} files go with one note")));
        }
        let attach = |path: &PathBuf| {
            let keep = || {
                let mut incoming = kept.receive()?;
                io::copy(&mut File::open(path)?, &mut incoming)?;
                incoming.keep()
            };
            let unkept = |error: io::Error| Refusal::new(format!("cannot attach {}: {error}", path.display()));
            let Stored { sum, kind, size } = keep().map_err(unkept)?;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Ok(Attached {
                sum,
                name: FileName::from(name.into_owned()),
                kind,
                size,
            })
        };
        self.files.iter().map(attach).collect()
    }
}

impl Command for TellArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let text = self.body_file.read()?.trim().to_owned();
        let files = match self.files.is_empty() {
            true => Vec::new(),
            false => self.attached(&ctx.company.owners_files()?)?,
        };
        let store = ctx.company.store(&checked)?;
        let again = ctx
            .company
            .acting(store)?
            .tell_owner(self.task.as_str(), Told { text, files })?;
        let already = match again {
            true => "\nYou wrote here today already: put what belongs together into one note.",
            false => "",
        };
        ctx.out
            .print(format_args!("told the owner in {}{already}\n", self.task))?;
        Ok(ExitCode::SUCCESS)
    }
}
