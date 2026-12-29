//! The repository a member works in, as its last calls show it. The folder of its shell
//! tells little: Claude Code sets it
//! back to the session's own checkout after each call.

use std::{
    collections::VecDeque,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    GitDir,
    Home,
    PullRequestRef,
    Repo,
    company::places,
};

use crate::cmd::hook::{
    call::ToolCall,
    heard::{
        Tail,
        commands,
    },
    triggers::Told,
};

/// The last calls that count. The place changes about 3.2 times in 100 calls, once in 31.
const CALLS: usize = 31;
/// The bytes of a transcript's end that hold as many calls: Claude Code cuts an output at 30,000 characters.
const END: u64 = 4 << 20;
/// The options whose value is the folder or the manifest a command works on.
const FOLDERS: [&str; 5] = ["-C", "--manifest-path", "--cwd", "--root", "--clone"];

/// A member's repository, and what shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workplace {
    /// The repository.
    pub repository: Repo,
    /// What shows it.
    pub by: Shown,
}

/// What shows where a member works, the surest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// A path one of its last calls names.
    Path(PathBuf),
    /// A repository or a pull request one of its last calls names.
    Named,
    /// The pull requests of its task, all of one repository.
    Task,
    /// The folder of its shell.
    Folder,
}

impl fmt::Display for Workplace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let repository = &self.repository;
        match &self.by {
            Shown::Path(path) => {
                write!(f, "{repository}, by your call on {}", path.display())
            }
            Shown::Named => write!(f, "{repository}, by a call of yours that names it"),
            Shown::Task => write!(f, "{repository}, by your task's pull requests"),
            Shown::Folder => write!(f, "{repository}, by your shell's folder"),
        }
    }
}

impl Workplace {
    /// Where the member of `transcript` works: its newest call that shows a repository, else the one repository of
    /// `opened`, its task's pull requests, else that of `folder`. None where nothing shows one.
    pub fn of(
        transcript: &Path,
        opened: impl IntoIterator<Item = PullRequestRef>,
        folder: &Path,
        home: &Home,
    ) -> io::Result<Option<Workplace>> {
        let size = fs::metadata(transcript)?.len();
        let tail = Tail {
            path: transcript.to_owned(),
            from: size.saturating_sub(END),
        };
        let mut last = VecDeque::with_capacity(CALLS);
        for telling in tail.tellings()? {
            if let Told::Call(call) = telling?.told {
                if last.len() == CALLS {
                    last.pop_front();
                }
                last.push_back(call);
            }
        }
        let shown = last
            .iter()
            .rev()
            .find_map(|call| Workplace::of_call(call, home));
        Ok(shown
            .or_else(|| {
                let mut repositories = opened.into_iter().map(|pull| pull.repo);
                let first = repositories.next()?;
                repositories
                    .all(|other| other == first)
                    .then_some(Workplace {
                        repository: first,
                        by: Shown::Task,
                    })
            })
            .or_else(|| {
                Some(Workplace {
                    repository: GitDir::of(folder)?.repository(places(), home)?,
                    by: Shown::Folder,
                })
            }))
    }

    /// Where `call` works: by the folder it goes to, else by another path it names, else by a repository or a pull
    /// request it names. A command another machine runs over `ssh` names none of ours.
    pub fn of_call(call: &ToolCall, home: &Home) -> Option<Workplace> {
        let given = &call.tool_input;
        let ran: Vec<_> = given.command.as_deref().map(commands).unwrap_or_default();
        let ours = || {
            ran.iter()
                .filter(|inner| !inner.within.contains("ssh "))
                .map(|inner| &inner.ran)
        };
        let after = |options: &'static [&'static str]| {
            ours().flat_map(move |ran| {
                let pairs = ran
                    .args
                    .windows(2)
                    .filter(|pair| options.contains(&pair[0].as_str()));
                pairs.map(|pair| pair[1].as_str())
            })
        };
        let gone = ours()
            .filter(|ran| ran.program == "cd")
            .filter_map(|ran| ran.args.first().map(String::as_str));
        let args = ours()
            .flat_map(|ran| &ran.args)
            .map(|arg| arg.trim_start_matches(['>', '<']));
        let named = [&given.file_path, &given.path]
            .into_iter()
            .flatten()
            .map(String::as_str);
        let by_path = named
            .chain(gone)
            .chain(after(&FOLDERS))
            .chain(args)
            .find_map(|path| {
                let path = Self::path(path, home)?;
                Some(Workplace {
                    repository: GitDir::of(path.ancestors().find(|part| part.exists())?)?
                        .repository(places(), home)?,
                    by: Shown::Path(path),
                })
            });
        by_path.or_else(|| {
            let repository = after(&["-R", "--repo"]).find_map(|repo| repo.parse().ok());
            let linked = || {
                PullRequestRef::linked(given.command.as_deref()?)
                    .next()
                    .map(|pull| pull.repo)
            };
            Some(Workplace {
                repository: repository.or_else(linked)?,
                by: Shown::Named,
            })
        })
    }

    /// The absolute path `text` writes, `~` and `$HOME` being `home`; none for any other text.
    fn path(text: &str, home: &Home) -> Option<PathBuf> {
        let under = ["~/", "$HOME/", "${HOME}/"]
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix));
        match under {
            Some(rest) => Some(home.path().join(rest)),
            None => text.starts_with('/').then(|| PathBuf::from(text)),
        }
    }
}
