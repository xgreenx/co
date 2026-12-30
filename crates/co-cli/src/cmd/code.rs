//! `co code`: code by its name, from the daemon's index of the repository in this folder.

use std::{
    env,
    fmt::Write as _,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_callers::{
    Index,
    Listed,
    MOST_TEXT,
    Meant,
    Shelf,
};
use co_core::{
    GitDir,
    Refusal,
    ShortSha as _,
    SteadyGit,
};
use co_messages::queue::QueueCheck;
use co_review::reading::{
    ByName,
    Printed,
};
use co_run::LentRepo;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        callers::{
            GIT,
            Here,
        },
        msg::Print as _,
    },
};

/// The most items that a list names.
const LISTED: usize = 60;
/// The most items that the outline of a file names: a script that a program wrote holds thousands.
const OUTLINE: usize = 400;
/// The most others of a name that stand beside the one that is printed.
const OTHERS: usize = 8;

/// `co code <name>…`
#[derive(Debug, Args)]
pub struct CodeArgs {
    /// A name by its last parts, such as `start` or `Duties::start`; a file, whose outline is printed; or a line of one, as
    /// `src/duty.rs:40`. Several at once share the room of one output.
    #[arg(required = true, value_name = "NAME")]
    names: Vec<String>,
}

/// The code of a clone with the index that tells who calls whom in it.
pub(crate) struct Indexed {
    folder: PathBuf,
    index: Index,
    /// The files that differ from the index's commit.
    differ: Vec<String>,
}

impl Indexed {
    /// That of the clone that holds `folder`; none where no commit at or before its last one has an index.
    pub(crate) fn at(
        folder: &Path,
        company: &Company<'_>,
        own: impl FnOnce(&Here) -> Option<Shelf>,
    ) -> Result<Option<Indexed>, Refusal> {
        if GitDir::of(folder).is_none() {
            return Err(Refusal::new(format!(
                "co code: {} is in no clone of a repository: run it in one",
                folder.display()
            )));
        }
        let here = Here::of(folder, &company.records_home()?)?;
        let head = here.commit(&["rev-parse", "--verify", "--quiet", "HEAD"])?;
        let Some(head) = head else {
            return Ok(None);
        };
        let daemon = Shelf::of(&company.state_dir()?, &here.repo);
        // Whatever folder it is asked in, git follows none of the settings there.
        let runner = SteadyGit::default();
        // Its own last commit is told best: by the daemon, or by a build that somebody asked for.
        let mut shelves = vec![daemon.clone(), daemon.pointed()];
        shelves.extend(own(&here));
        let mut found = None;
        for shelf in shelves {
            if found.is_none() && shelf.holds(&head)? {
                found = shelf.nearest_index(&here.clone, &head, &runner)?;
            }
        }
        if found.as_ref().is_none_or(|index| *index.commit() != head) {
            let nearest = daemon.nearest_index(&here.clone, &head, &runner)?;
            found = nearest.or(found);
        }
        let Some(index) = found else {
            return Ok(None);
        };
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(&here.clone).map_err(Refusal::of)?;
        let lent = lent
            .over(&here.clone)
            .at_most("the lines that changed in this folder", MOST_TEXT);
        let (index, differ) = index
            .laid_on(|words| lent.git(words))
            .map_err(Refusal::of)?;
        Ok(Some(Indexed {
            folder: here.clone,
            index,
            differ,
        }))
    }

    /// What `word` means there; its path may begin with that of the clone.
    pub(crate) fn meant(&self, word: &str) -> Meant {
        let below = Path::new(word).strip_prefix(&self.folder).ok();
        self.index
            .meant(below.and_then(Path::to_str).unwrap_or(word))
    }

    /// The first line: which commit tells the callers, and of which files it does not know the newest code.
    fn begins(&self) -> String {
        let commit = self.index.commit().short_sha();
        let mut told = match self.differ.len() {
            0 => format!("The code of {commit}, by its index.\n"),
            differ => format!(
                "The code as it stands in this folder. Who calls whom is read at {commit}: calls that came or went since are not known. \
                 Files that differ from that commit: {differ}.\n"
            ),
        };
        for gap in self.index.gaps() {
            writeln!(told, "- {gap}").ok();
        }
        told
    }

    /// That it holds no `word`, and why code of that name may be there all the same.
    fn lacks(&self, word: &str) -> String {
        format!(
            "\nThe index of {} holds no `{word}`. `git grep --untracked` finds what is newer than that, and what is no code.\n",
            self.index.commit().short_sha()
        )
    }

    /// What `names` mean, each with its code, and whether one of them means anything.
    fn told(
        &self,
        names: &[String],
        printed: Printed,
    ) -> Result<(String, bool), Refusal> {
        let mut told = self.begins();
        let mut items: Vec<Listed> = Vec::new();
        let mut is_found = false;
        for word in names {
            let meant = self.meant(word);
            is_found |= meant != Meant::Nothing;
            match meant {
                Meant::One(item, others) => {
                    if !others.is_empty() {
                        let head = format!("\nOthers whose names end with `{word}`:\n");
                        told += &(head + &others.listed(OTHERS));
                    }
                    if !items.contains(&item) {
                        items.push(item);
                    }
                }
                Meant::Several(all) => {
                    writeln!(
                        told,
                        "\n{} have a name that ends with `{word}`: ask for one by more of its name, or by its file and line.",
                        all.len()
                    )
                    .ok();
                    told += &all.listed(LISTED);
                }
                Meant::File(file, holds) => {
                    writeln!(told, "\n{file} holds {}:", holds.len()).ok();
                    for item in holds.iter().take(OUTLINE) {
                        writeln!(
                            told,
                            "{:>6}  `{}`, {}",
                            item.at.line, item.name, item.what
                        )
                        .ok();
                    }
                    if holds.len() > OUTLINE {
                        writeln!(told, "- {} more", holds.len() - OUTLINE).ok();
                    }
                }
                Meant::Files(files) => {
                    writeln!(told, "\n{} files end with `{word}`:", files.len()).ok();
                    for file in files.iter().take(LISTED) {
                        writeln!(told, "- {file}").ok();
                    }
                }
                Meant::Nothing => told += &self.lacks(word),
            }
        }
        let mut code = ByName::of(&self.folder, printed, told.len());
        let items = items.iter().map(|item| {
            let head = format!("\n## `{}`, {}\n", item.name, item.what);
            (head, self.index.around(item))
        });
        told += &code.told(&items.collect::<Vec<_>>())?;
        Ok((told, is_found))
    }
}

/// Items that are named by a line each.
trait InLines {
    /// The first `most` of them, and how many more there are.
    fn listed(&self, most: usize) -> String;
}

impl InLines for Vec<Listed> {
    fn listed(&self, most: usize) -> String {
        let mut told: String = self
            .iter()
            .take(most)
            .map(|item| format!("- {item}\n"))
            .collect();
        if self.len() > most {
            writeln!(told, "- {} more", self.len() - most).ok();
        }
        told
    }
}

impl Command for CodeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let folder = env::current_dir()
            .map_err(|error| Refusal::new(format!("co code: {error}")))?;
        let own = |here: &Here| here.own(ctx).ok();
        let Some(indexed) = Indexed::at(&folder, &ctx.company, own)? else {
            return Err(Refusal::new(
                "co code: no commit at or before the last one here has an index: the daemon makes them of main and of the open \
                 requests of the repositories that it follows"
                    .to_owned(),
            ));
        };
        let printed = Printed::of(ctx.company.env());
        let (told, is_found) = indexed.told(&self.names, printed)?;
        ctx.out.print(told)?;
        Ok(match is_found {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }
}
