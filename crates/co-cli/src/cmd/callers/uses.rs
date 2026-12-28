//! `co callers uses`: where else the names are used that a change takes away or alters.

use std::{
    fmt::Write as _,
    path::{
        Path,
        PathBuf,
    },
};

use clap::Args;
use co_callers::{
    Beside,
    FileNames,
    Found,
    Shelf,
    Uses,
};
use co_core::{
    Build,
    Globs,
    Refusal,
    Repo,
    Sha,
    System,
};
use co_github::{
    Mirror,
    Mirrors,
};
use co_ledger::Projects;
use co_review::sets::Questions;

use super::followed::{
    Answered,
    Change,
    Makers,
};
use crate::{
    Context,
    cmd::daemon::copies::{
        CopyUse,
        StateCopies,
    },
};

/// `co callers uses [<head or link>] [--since <base>] [--name <name>]`
#[derive(Debug, Args)]
pub struct UsesArgs {
    /// The change's last commit, or the link of a pull request, which is read in any folder.
    #[arg(default_value = "HEAD")]
    of: Change,
    /// The commit it starts from, in place of where it left origin's main, or the base of the request.
    #[arg(long)]
    since: Option<String>,
    /// Tell this name alone, as it is written, such as `--foo`; once for each of several.
    #[arg(long, value_name = "NAME", allow_hyphen_values = true)]
    name: Vec<String>,
}

/// The other repositories of a project, in the copies that the daemon keeps of them.
#[derive(Debug)]
pub(crate) struct Neighbours {
    kept: Vec<Beside>,
    /// Those that the daemon has not copied yet, so nobody looks there.
    missing: Vec<Repo>,
}

impl Neighbours {
    /// Those of `repo` by the projects in `build`, where the daemon's folder is `state`.
    pub(crate) fn of(
        state: PathBuf,
        build: &Build,
        repo: &Repo,
    ) -> Result<Neighbours, Refusal> {
        let copies = StateCopies::of(state).at(CopyUse::Names);
        let projects = Projects::if_there(build)?.unwrap_or_default();
        let beside = projects.beside(repo).into_iter();
        let beside = beside.map(|repo| Beside {
            git_dir: Mirrors::git_dir(&copies, &repo),
            commit: Mirror::NEWEST.to_owned(),
            repo,
        });
        let (kept, missing): (Vec<_>, Vec<_>) =
            beside.partition(|one| Mirror::has_newest(&one.git_dir));
        for Beside { repo, .. } in &missing {
            tracing::warn!(%repo, "co callers: the daemon has no copy of it yet, so nobody looks there");
        }
        Ok(Neighbours {
            kept,
            missing: missing.into_iter().map(|one| one.repo).collect(),
        })
    }

    /// The names used that the change from `base` to `head` in `clone` takes away or alters, but for the files `past`;
    /// `shelf` holds the indexes.
    pub(crate) fn uses(
        &self,
        shelf: &Shelf,
        clone: &Path,
        (base, head): (&Sha, &Sha),
        past: &Globs,
    ) -> Result<Found, Refusal> {
        let uses = Uses {
            clone,
            base,
            head,
            beside: &self.kept,
            past,
        };
        Ok(shelf.uses(&uses, &System::default())?)
    }
}

impl UsesArgs {
    pub fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let followed = self.of.followed(self.since.as_deref(), ctx)?;
        let here = &followed.here;
        let indexed = followed.told(Makers::Daemon, ctx, |shelf| {
            Ok(shelf.holds(&followed.head)?.then(|| shelf.clone()))
        });
        let shelf = match indexed {
            Ok(Answered::Now(shelf)) => shelf,
            Ok(Answered::Waits(_)) => followed.knowing()?.clone(),
            Err(error) => {
                tracing::warn!(%error, "co callers: the names are read without an index");
                followed.knowing()?.clone()
            }
        };
        let past = Questions::of(ctx.company.build())?.map(|questions| questions.past());
        let neighbours =
            Neighbours::of(ctx.company.state_dir()?, ctx.company.build(), &here.repo)?;
        let Found {
            mut used,
            too_many,
            read,
            not_known,
            unseen,
            unread,
        } = neighbours.uses(
            &shelf,
            &here.clone,
            (&followed.base, &followed.head),
            &past.unwrap_or_default(),
        )?;
        used.retain(|used| self.name.is_empty() || self.name.contains(&used.name));
        let mut text = String::new();
        match &not_known {
            _ if read.is_empty() && !unseen.is_empty() => {}
            _ if read.is_empty() => text.push_str(
                "Read: nothing, since the change touches no Rust code but tests.\n",
            ),
            Some(why) => {
                let _ = writeln!(
                    text,
                    "Not read: {}, the Rust code that the change touches: {why}.",
                    FileNames(&read)
                );
            }
            None => {
                let _ = writeln!(
                    text,
                    "Read: the names in {}, the Rust code that the change touches, tests aside.",
                    FileNames(&read)
                );
            }
        }
        if !unseen.is_empty() {
            let _ = writeln!(
                text,
                "Not read: {}. No crate that was compiled holds them, so co can't tell what uses their names.",
                FileNames(&unseen)
            );
        }
        if !unread.is_empty() {
            let _ = writeln!(
                text,
                "Not read: {}. co reads the names of Rust alone, so it can't tell what uses those of these files.",
                FileNames(&unread)
            );
        }
        if let Some(names) = too_many {
            let _ = writeln!(
                text,
                "Not looked for: {names} of the change, which are too many."
            );
        } else if used.is_empty()
            && !read.is_empty()
            && not_known.is_none()
            && unseen.is_empty()
        {
            text.push_str(
                "No script, workflow, text or settings file uses a name that the change takes away or alters.\n",
            );
        }
        for used in used {
            let is = if used.gone { "gone" } else { "altered" };
            let _ = writeln!(
                text,
                "{} of {}, {}: {is}, {} uses",
                used.name,
                used.of,
                used.at,
                used.uses.len()
            );
            for one in used.uses {
                let _ = writeln!(text, "  {one}: {}", one.text);
            }
        }
        for repo in &neighbours.missing {
            let _ = writeln!(
                text,
                "Not looked in {repo}: the daemon has no copy of it yet."
            );
        }
        Ok(text)
    }
}
