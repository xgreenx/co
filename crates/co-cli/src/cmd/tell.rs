//! `co tell`: a member's note to the owner, in the task's talk on the page.

use std::{
    path::PathBuf,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Late,
    Refusal,
    TimePart,
    Told,
    daemon::ask,
};
use co_messages::{
    files::Picked,
    msg::answer_files::NoteFilesRoute,
    question::About,
    queue::QueueCheck,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        BodyFile,
        Print as _,
    },
};

/// Tell the owner what happened in a task you work on: a step that ended, a result with its numbers, a choice made
/// without them, a changed plan. It stands in the task's talk on their page, and in that of the subtask it names. It asks
/// nothing: a question is `co ask`.
#[derive(Debug, Args)]
pub struct TellArgs {
    /// The subtask that it is about, `T-0001/Menu`, or the whole task, `T-0001`.
    pub about: About,
    /// The note; - reads standard input.
    #[arg(long)]
    pub body_file: BodyFile,
    /// A picture, a PDF or another file of your own work folder that goes with it; once for each.
    #[arg(long = "file")]
    pub files: Vec<PathBuf>,
    /// The note answers why the time of the subtask ran out: the part that took it, work, reviews or queues.
    #[arg(long)]
    pub part: Option<TimePart>,
}

impl Command for TellArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let text = self.body_file.read()?.trim().to_owned();
        let About { task, row } = &self.about;
        let row = row.as_ref().map(ToString::to_string);
        let (row, late) = match (row, self.part) {
            (Some(row), Some(part)) => (None, Some(Late { row, part })),
            (None, Some(_)) => {
                return Err(Refusal::new(format!(
                    "--part is about the time of one subtask: name it, `co tell {task}/<subtask> --part …`"
                )))
            }
            (row, None) => (row, None),
        };
        let note = Told {
            text,
            files: Vec::new(),
            row,
            late,
        };
        let company = &ctx.company;
        let store = company.store(&checked)?;
        let again = company.acting(store)?.tell_owner(task.as_str(), note, || {
            if self.files.is_empty() {
                return Ok(Vec::new());
            }
            let (daemon, outbox) = (company.daemon()?, company.outbox()?);
            let files = outbox.store_all(&self.files, daemon)?;
            ask::<NoteFilesRoute>(
                daemon,
                &files.iter().cloned().map(Picked::from).collect(),
                ANSWER,
            )?;
            Ok(files)
        })?;
        let already = match again {
            true => {
                "\nYou wrote here today already: put what belongs together into one note."
            }
            false => "",
        };
        ctx.out
            .print(format_args!("told the owner in {}{already}\n", self.about))?;
        Ok(ExitCode::SUCCESS)
    }
}
