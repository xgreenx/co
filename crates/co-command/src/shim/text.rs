//! The text a gh call writes to a PR, an issue or a release, and what the shim tells its writer: a number that is no
//! link, and an `@name` that notifies a stranger.

use std::{
    fmt,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read,
        Seek,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_github::LoginFile as _;

use super::{
    Expanded,
    GhCall,
    Prose,
    Shim,
};
use crate::{
    args::GhArgs,
    reads::Shown,
};

/// Where a gh call's text stands on GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A pull request's description, where a number of its own repository stands bare.
    PullRequest,
    /// An issue's description.
    Issue,
    /// A comment, one given with a close or a reopen included.
    Comment,
    /// A review.
    Review,
    /// A release's notes.
    Release,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Place::PullRequest => "PR body",
            Place::Issue => "issue",
            Place::Comment => "comment",
            Place::Review => "review",
            Place::Release => "release notes",
        })
    }
}

/// The flags one gh command takes its text with.
#[derive(Clone, Copy, Debug)]
struct TextFlags {
    /// The flags whose value is the text.
    text: [&'static str; 2],
    /// The flags whose value names the file that holds it, `-` for standard input.
    file: &'static [&'static str],
}

/// The flags of every command that takes a body.
const BODY: TextFlags = TextFlags {
    text: ["--body", "-b"],
    file: &["--body-file", "-F"],
};

/// The flags of a close and a reopen.
const COMMENT: TextFlags = TextFlags {
    text: ["--comment", "-c"],
    file: &[],
};

/// The flags of a release.
const NOTES: TextFlags = TextFlags {
    text: ["--notes", "-n"],
    file: &["--notes-file", "-F"],
};

/// gh's commands at 2.87 that write a text, by command and subcommands.
const WRITES: [(&str, &[&str], Place, TextFlags); 8] = [
    ("pr", &["create", "new", "edit"], Place::PullRequest, BODY),
    ("pr", &["comment"], Place::Comment, BODY),
    ("pr", &["review"], Place::Review, BODY),
    ("pr", &["close", "reopen"], Place::Comment, COMMENT),
    ("issue", &["create", "new", "edit"], Place::Issue, BODY),
    ("issue", &["comment"], Place::Comment, BODY),
    ("issue", &["close", "reopen"], Place::Comment, COMMENT),
    ("release", &["create", "new", "edit"], Place::Release, NOTES),
];

/// Where a gh call takes its text from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The argument itself.
    Argument(String),
    /// The file of this name.
    File(String),
    /// Standard input.
    Input,
}

/// The text a gh call writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// Where it stands on GitHub.
    pub place: Place,
    /// Where gh takes it from.
    pub source: Source,
}

impl Source {
    /// The file `name`, `-` for standard input.
    pub(crate) fn named(name: String) -> Source {
        if name == "-" {
            Source::Input
        } else {
            Source::File(name)
        }
    }
}

impl TextFlags {
    /// The text the last of these flags among `args` gives, as gh reads them: `--body x`, `--body=x`, `-b x`, `-bx`
    /// or `-b=x`.
    fn source(self, args: &[String]) -> Option<Source> {
        let mut found = None;
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let mut value = |flags: &[&str]| {
                let (flag, attached) = flags
                    .iter()
                    .filter_map(|flag| Some((*flag, arg.strip_prefix(flag)?)))
                    .find(|(flag, attached)| {
                        !flag.starts_with("--")
                            || attached.is_empty()
                            || attached.starts_with('=')
                    })?;
                match attached {
                    "" => rest.next().cloned(),
                    _ if flag.starts_with("--") => {
                        attached.strip_prefix('=').map(str::to_owned)
                    }
                    _ => Some(attached.strip_prefix('=').unwrap_or(attached).to_owned()),
                }
            };
            if let Some(text) = value(&self.text) {
                found = Some(Source::Argument(text));
            } else if let Some(file) = value(self.file) {
                found = Some(Source::named(file));
            }
        }
        found
    }
}

impl GhCall<'_> {
    /// The text the call writes to a PR, an issue or a release; None for a call that names none.
    pub fn written(self) -> Option<Written> {
        let (command, verb) = (self.command()?, self.verb()?);
        let (_, _, place, flags) = WRITES
            .iter()
            .find(|(name, verbs, ..)| *name == command && verbs.contains(&verb))?;
        Some(Written {
            place: *place,
            source: flags.source(&GhArgs::of(self.args()).rest)?,
        })
    }
}

/// What the shim tells the writer of a text, and the standard input it read.
#[derive(Debug, Default)]
pub struct Advice {
    /// One line for each kind of fault.
    pub lines: Vec<String>,
    /// The text the call writes, where it writes one that reads.
    pub text: Option<String>,
    /// The standard input the shim read, from its start, for gh to read; None when it read none.
    pub input: Option<File>,
}

/// Whether logins work on a repository.
#[derive(Debug, Default)]
struct Looked {
    /// Those that GitHub does not know there.
    strangers: Vec<String>,
    /// Those of which nobody could tell.
    untold: Vec<String>,
}

impl Shim<'_> {
    /// What is wrong with the text the gh call `args` writes; `daemon` gives what a read on the owner's login prints,
    /// none where the daemon runs none. Where the shim itself fails, on a file it cannot read, it says nothing. The one
    /// error is standard input it read and could not keep: gh would write a cut text.
    pub fn advice(
        &self,
        args: &[String],
        input: &mut impl Read,
        daemon: impl Fn(&[String]) -> Option<Shown>,
    ) -> io::Result<Advice> {
        let Ok(Expanded::Args(args)) = self.expand_gh(args) else {
            return Ok(Advice::default());
        };
        let Ok(call) = GhCall::of(&args) else {
            return Ok(Advice::default());
        };
        let mut lines: Vec<String> = self.unsearched(call).into_iter().collect();
        let Some(Written { place, source }) = call.written() else {
            return Ok(Advice {
                lines,
                ..Advice::default()
            });
        };
        let mut kept = None;
        let text = match source {
            Source::Argument(text) => text,
            Source::File(name) => match self.body_file(&name) {
                Some(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                None => {
                    return Ok(Advice {
                        lines,
                        ..Advice::default()
                    });
                }
            },
            Source::Input => {
                let Ok(file) = tempfile::tempfile() else {
                    return Ok(Advice {
                        lines,
                        ..Advice::default()
                    });
                };
                let (file, bytes) = Shim::keep(file, input)?;
                kept = Some(file);
                String::from_utf8_lossy(&bytes).into_owned()
            }
        };
        let prose = Prose::from(text.as_str());
        let numbers = prose.numbers();
        if place != Place::PullRequest && !numbers.is_empty() {
            lines.push(format!(
                "write each number in the {place} as its full link, https://github.com/<owner>/<repo>/pull/<n>: {}",
                numbers.join(", ")
            ));
        }
        lines.extend(self.strangers(call, place, &prose.logins(), daemon));
        Ok(Advice {
            lines,
            text: Some(text),
            input: kept,
        })
    }

    /// All of `input`, and `file` with it, read from its start.
    pub(crate) fn keep(
        mut file: File,
        input: &mut impl Read,
    ) -> io::Result<(File, Vec<u8>)> {
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes)?;
        file.write_all(&bytes)?;
        file.rewind()?;
        Ok((file, bytes))
    }

    /// The bytes of the body file `name`: a regular file outside `/dev`, as gh would find any other read to its end.
    /// macOS calls `/dev/stdin` regular when it is a heredoc.
    pub(crate) fn body_file(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.regular(name)?).ok()
    }

    /// The path of the regular file `name` outside `/dev`; None for anything else.
    pub(crate) fn regular(&self, name: &str) -> Option<PathBuf> {
        let path = fs::canonicalize(Path::new(self.cwd).join(name)).ok()?;
        (!path.starts_with("/dev") && path.is_file()).then_some(path)
    }

    /// The lines on those of `logins` who do not work on the call's repository, which can assign them nothing, and on
    /// those of whom GitHub did not tell it.
    fn strangers(
        &self,
        call: GhCall<'_>,
        place: Place,
        logins: &[&str],
        daemon: impl Fn(&[String]) -> Option<Shown>,
    ) -> Vec<String> {
        if logins.is_empty() {
            return Vec::new();
        }
        let Some(repo) = self.repo_of(call) else {
            return Vec::new();
        };
        let mut looked = Looked::default();
        for login in logins {
            let args = [
                "api",
                "--silent",
                &format!("repos/{repo}/assignees/{login}"),
            ]
            .map(str::to_owned);
            match daemon(&args).or_else(|| self.own(&args)) {
                Some(shown) if shown.code == 0 => {}
                Some(shown) if shown.err.contains("(HTTP 404)") => {
                    looked.strangers.push(format!("@{login}"))
                }
                _ => looked.untold.push(format!("@{login}")),
            }
        }
        let strangers = (!looked.strangers.is_empty()).then(|| {
            format!(
                "nobody on {repo} has the login the {place} names, and GitHub notifies whoever owns it; put a role, a \
                 placeholder or a package in backticks: {}",
                looked.strangers.join(", ")
            )
        });
        let untold = (!looked.untold.is_empty()).then(|| {
            format!(
                "whether somebody on {repo} has the login the {place} names was not looked up: {}",
                looked.untold.join(", ")
            )
        });
        strangers.into_iter().chain(untold).collect()
    }

    /// What this process's own gh prints for `args` on the owner's login; none where that is closed to it.
    fn own(&self, args: &[String]) -> Option<Shown> {
        if self.env.login_closed() {
            return None;
        }
        let argv = [self.real.to_owned()]
            .into_iter()
            .chain(args.iter().cloned());
        let done = self.run_as_owner(argv).ok()?;
        Some(Shown {
            out: String::from_utf8_lossy(&done.stdout).into_owned(),
            err: String::from_utf8_lossy(&done.stderr).into_owned(),
            code: done
                .code
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1),
        })
    }
}
