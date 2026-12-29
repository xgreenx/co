//! `co unreleased`: what is built and does not serve yet, from the settings and from what `main` has beyond this program.

use std::{
    fmt::{
        Display,
        Write as _,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Build,
    Refusal,
    company::PROGRAM_REPOSITORY,
};
use co_github::GitHub;
use co_messages::queue::QueueCheck;
use co_watch::unreleased::{
    Merged,
    Unreleased,
};

use crate::{
    Checked,
    Command,
    Context,
    Provenance,
    cmd::{
        msg::Print as _,
        settings::Setting,
        update::version::Trials,
    },
};

/// The branch that the versions are built from.
const MAIN: &str = "main";

/// `co unreleased`.
#[derive(Debug, Args)]
pub struct UnreleasedArgs {}

impl Command for UnreleasedArgs {
    /// It reads the settings and GitHub, and writes nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let build = Build::at(ctx.company.main_checkout()?.join("build"));
        let unreleased = Unreleased::of(&build)?.unwrap_or_default();
        let (switched, unread) = Setting::switched(&build);
        let off = unreleased.off(&switched).map(ToString::to_string);
        let unsaid = unreleased.unsaid(&switched).into_iter();
        let unsaid = unsaid.map(|switch| format!("- {switch}: no entry says why"));
        let off: Vec<String> = off.chain(unsaid).collect();
        let tried: Vec<_> = unreleased.tried().collect();
        let mut told = String::new();
        UnreleasedArgs::part(&mut told, "Switched off", &off);
        for entry in unreleased.gone(&switched) {
            let _ = writeln!(told, "build/{}: {entry}", Unreleased::FILE);
        }
        for file in unread {
            let _ = writeln!(
                told,
                "Not read, so what it switches off is missing here: {file}"
            );
        }
        UnreleasedArgs::part(&mut told, "On trial", &tried);
        // What the settings say stands without GitHub too.
        ctx.out.print(told)?;
        let merged = match Provenance::here().commit() {
            Some(serves) => UnreleasedArgs::merged(&ctx.company.github()?, serves, &build)?,
            None => "This program names no commit of main, so nobody can tell what waits for a version.\n".to_owned(),
        };
        ctx.out.print(merged)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl UnreleasedArgs {
    /// Writes the part `head` with each of `items` into `told`.
    fn part(told: &mut String, head: &str, items: &[impl Display]) {
        let _ = writeln!(told, "{head}: {}", items.len());
        for item in items {
            let _ = writeln!(told, "{item}");
        }
        told.push('\n');
    }

    /// What `main` has beyond the commit `serves`, and who brings the version that has it.
    pub fn merged(
        github: &dyn GitHub,
        serves: &str,
        build: &Build,
    ) -> Result<String, Refusal> {
        let repo = PROGRAM_REPOSITORY.parse().map_err(Refusal::of)?;
        let compare = github.compare(&repo, serves, MAIN).map_err(Refusal::of)?;
        let Merged { titles, untold } = Merged::of(&compare);
        let brings = match Trials::of(build)?.next {
            Some(_) => "the daemon brings it by itself",
            None => "a member brings it with `co version next`",
        };
        let titles: Vec<String> = titles
            .into_iter()
            .map(|title| format!("- {title}"))
            .collect();
        let mut told = String::new();
        UnreleasedArgs::part(
            &mut told,
            &format!(
                "Merged after {serves}, which serves, on with the next version; {brings}"
            ),
            &titles,
        );
        for file in untold {
            let _ = writeln!(told, "GitHub did not tell what {file} adds.");
        }
        Ok(told)
    }
}
