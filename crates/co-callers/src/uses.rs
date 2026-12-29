//! Where a name is used that a change takes away or alters, by the name alone: in the scripts, the workflows and the texts
//! of this repository and of those beside it, and in their settings.

use std::{
    collections::{
        BTreeSet,
        VecDeque,
    },
    ffi::OsStr,
    fmt,
    iter,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Globs,
    Repo,
    RunError,
    Sha,
    company::PUBLIC_REPOSITORIES,
};
use co_facts::Shape;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Index,
    Place,
    names::{
        Name,
        NameKind,
        Names,
        Programs,
        TooMany,
    },
    testcode::TestFiles,
    texts::{
        Files,
        MOST_TEXT,
    },
};

/// How long one git may take.
const GIT: Duration = Duration::from_secs(30);
/// What is not searched: code, whose compiler finds a name that is gone, what programs write, and cargo's own settings.
const PASSED_OVER: [&str; 5] = ["*.rs", "*.json", "*.jsonc", "*.lock", "*Cargo.toml"];
/// The most bytes that the commands and options looked for take, and those that the fields and words do: one git gets them
/// all in its arguments.
const SOUGHT: usize = 256 * 1024;
/// What a name takes there beside its letters.
const ARGUMENT: usize = 32;
/// The most bytes of lines that are compared, each line once for each word looked for.
const COMPARED: usize = 1 << 30;
/// The most lines that are told of all names.
const LINES: usize = 20_000;
/// How many looks at a type the commands and options may take, all together: each altered one looks for each of its ways
/// at each type with a name like it.
const LOOKS: usize = 1_000_000;
/// How many lines above the one with an option may hold its command, each of which ends with a backslash.
const ABOVE: usize = 10;
/// Why the names of code are not known that no compiler read.
const READ_BY_HAND: &str = "its index was kept by hand, and such a one has no names";
/// How many characters of a line that uses a name are told.
const SHOWN: usize = 120;

/// A repository beside the one that changes.
#[derive(Clone, Debug)]
pub struct Beside {
    /// Which.
    pub repo: Repo,
    /// A git folder that holds it.
    pub git_dir: PathBuf,
    /// The commit that is searched there, by any name git knows.
    pub commit: String,
}

/// A change whose names are looked for.
#[derive(Clone, Copy, Debug)]
pub struct Uses<'u> {
    /// A clone that holds both commits.
    pub clone: &'u Path,
    /// The commit that the change starts from.
    pub base: &'u Sha,
    /// Its last commit.
    pub head: &'u Sha,
    /// The repositories beside this one.
    pub beside: &'u [Beside],
    /// The files that tell what was, such as a list of changes: a name stands there rightly.
    pub past: &'u Globs,
    /// Why its last commit has no index, by whoever looked already; the shelf looks where nobody did.
    pub why_none: Option<&'u str>,
}

/// The Rust code before a change and after it.
#[derive(Clone, Copy, Debug)]
pub enum Read<'u> {
    /// As the compiler read it.
    Compiled {
        /// Before the change.
        before: &'u Index,
        /// After it.
        after: &'u Index,
    },
    /// Not at all: why, in a clause.
    Not(&'u str),
}

/// What is found of the names that a change takes away or alters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Those that are used, in the order of the names.
    pub used: Vec<Used>,
    /// Those that are too many to look for.
    pub too_many: Option<TooManyNames>,
    /// The files of Rust code that the change touches, tests aside: where the names were read.
    pub read: Vec<String>,
    /// Why the names in those are not known, in a clause; none where they are.
    pub not_known: Option<String>,
    /// The others of those, which stand before the change or after it and which the compiler did not read there.
    pub unseen: Vec<String>,
    /// The files of code in another language that the change touches, tests aside: what uses their names nobody can
    /// tell.
    pub unread: Vec<String>,
}

/// The endings of the files of code in other languages than Rust, whose names nobody reads.
const OTHER_CODE: [&str; 20] = [
    "c", "cc", "cpp", "cs", "go", "h", "hpp", "java", "js", "jsx", "kt", "mjs", "php",
    "py", "rb", "scala", "sol", "swift", "ts", "tsx",
];

/// How many names of files [`FileNames`] tells.
const FILES_TOLD: usize = 5;

/// Names of files as a reader is told them: the first few, each quoted on one line, and a count of the rest. A name may
/// hold a line break, and a change may touch hundreds of files.
pub struct FileNames<'f>(pub &'f [String]);

impl fmt::Display for FileNames<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (nth, name) in self.0.iter().take(FILES_TOLD).enumerate() {
            let comma = if nth == 0 { "" } else { ", " };
            write!(f, "{comma}{name:?}")?;
        }
        match self.0.len().saturating_sub(FILES_TOLD) {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// Names of a change that nobody looks for, since they are too many.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TooManyNames {
    /// The commands and the options.
    Commands,
    /// Every one.
    All,
}

impl fmt::Display for TooManyNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TooManyNames::Commands => "the commands and the options",
            TooManyNames::All => "the names",
        })
    }
}

impl Found {
    /// Nothing, where the names are too many.
    const NONE: Found = Found {
        used: Vec::new(),
        too_many: Some(TooManyNames::All),
        read: Vec::new(),
        not_known: None,
        unseen: Vec::new(),
        unread: Vec::new(),
    };
}

/// A name that a change takes away or alters, and that is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Used {
    /// What it is.
    pub kind: NameKind,
    /// The name as it is written.
    pub name: String,
    /// The type that declares it.
    pub of: String,
    /// Whether the change takes it away.
    pub gone: bool,
    /// Where it is declared: before the change where that takes it away, else after it.
    pub at: Place,
    /// Each line that uses it, those of this repository first.
    pub uses: Vec<Use>,
}

/// A line that uses a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// Its repository; none for the one that changes.
    pub repo: Option<Repo>,
    /// Where it stands.
    pub at: Place,
    /// Its text, a long one cut short.
    pub text: String,
}

impl fmt::Display for Use {
    /// Where it stands. Of another repository that the settings do not list as one that strangers read, the place says so
    /// itself: whoever writes of it in a thread of the change sees it there.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(repo) = &self.repo else {
            return self.at.fmt(f);
        };
        write!(f, "{repo} {}", self.at)?;
        let listed = |public: &&str| public.eq_ignore_ascii_case(repo.as_str());
        match PUBLIC_REPOSITORIES.iter().any(listed) {
            true => Ok(()),
            false => f.write_str(" (not listed as public: tell the name alone)"),
        }
    }
}

/// A git folder and what runs git there.
#[derive(Clone, Copy)]
struct Repository<'r> {
    folder: &'r Path,
    runner: &'r dyn CommandRunner,
}

impl Repository<'_> {
    /// `what` git's `args` print; nothing where a search finds nothing.
    fn git(&self, what: &'static str, args: &[&str]) -> Result<String, RunError> {
        let command = Command::git(args, GIT)
            .cwd(self.folder)
            .env(Env::current().real().for_repo())
            .at_most(what, MOST_TEXT);
        let done = self.runner.run(&command)?;
        if done.code == Some(1) && done.stderr.is_empty() {
            return Ok(String::new());
        }
        Ok(String::from_utf8_lossy(&done.checked()?.stdout).into_owned())
    }
}

/// A name that may be used.
struct Sought<'n> {
    name: &'n Name,
    gone: bool,
    at: &'n Place,
    /// What a line holds that uses it, one of them.
    writes: BTreeSet<String>,
    /// The words of which one has to stand on the line too; empty where the name says enough.
    with: BTreeSet<String>,
}

/// A file of Rust code that a change touches.
struct Touched {
    file: String,
    /// Whether it is there before the change.
    stood: bool,
    /// Whether it is there after it.
    stands: bool,
}

impl Uses<'_> {
    /// Each name that the change takes away or alters and that is used.
    /// The Rust code is `read`.
    pub fn found(
        &self,
        read: Read<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Found, RunError> {
        let own = Repository {
            folder: self.clone,
            runner,
        };
        let usual = TestFiles::default();
        let tests = match read {
            Read::Compiled { after, .. } => &after.test_files,
            Read::Not(_) => &usual,
        };
        let (changed, unread) = self.changed(own, tests)?;
        let is_unseen = |one: &Touched| match read {
            Read::Compiled { before, after } => {
                one.stood && before.lacks(&one.file)
                    || one.stands && after.lacks(&one.file)
            }
            Read::Not(_) => false,
        };
        let (unseen, changed): (Vec<_>, Vec<_>) =
            changed.into_iter().partition(is_unseen);
        let [unseen, changed]: [Vec<String>; 2] =
            [unseen, changed].map(|all| all.into_iter().map(|one| one.file).collect());
        let files = |found: Found| Found {
            read: changed.clone(),
            unseen,
            unread,
            ..found
        };
        if changed.is_empty() {
            return Ok(files(Found::default()));
        }
        let known = match read {
            Read::Compiled { before, after } => {
                let shapes = before.shapes.as_ref().zip(after.shapes.as_ref());
                shapes.zip(Some((&before.commit, &after.commit)))
            }
            Read::Not(_) => None,
        };
        let Some(((before, after), (base, head))) = known else {
            let why = match read {
                Read::Not(why) => why,
                Read::Compiled { .. } => READ_BY_HAND,
            };
            return Ok(files(Found {
                not_known: Some(why.to_owned()),
                ..Found::default()
            }));
        };
        let touched: BTreeSet<&str> = changed.iter().map(String::as_str).collect();
        let of_change = |shapes: &[Shape]| {
            let shapes = shapes.iter();
            let shapes = shapes.filter(|shape| touched.contains(shape.file.as_str()));
            Names::of(shapes, &Programs::default())
        };
        let (old, new) = (of_change(before), of_change(after));
        let newcomers = new.newcomers(&old);
        // A type that moved to another file has the same names there.
        let altered = old.names.iter().filter_map(|(name, before)| {
            match new.same(name, &newcomers) {
                None => Some((name, true, &before.at)),
                Some(after) if after.read_as != before.read_as => {
                    Some((name, false, &after.at))
                }
                Some(_) => None,
            }
        });
        let altered: Vec<_> = altered.collect();
        let of_commands = |kind| matches!(kind, NameKind::Command | NameKind::Option);
        let all = |shapes: &[Shape], commit: &Sha| {
            let programs = Programs::of(&Files {
                clone: self.clone,
                commit,
                runner,
            })?;
            Ok::<_, RunError>(Names::of(shapes, &programs))
        };
        let (before, after) =
            match altered.iter().any(|(name, ..)| of_commands(name.kind)) {
                true => (all(before, base)?, all(after, head)?),
                false => Default::default(),
            };
        let (commands, plain): (Vec<_>, Vec<_>) = altered
            .into_iter()
            .partition(|(name, ..)| of_commands(name.kind));
        let plain = plain.into_iter().filter(|(name, ..)| name.has_words());
        let plain = plain.map(|(name, gone, at)| Sought {
            name,
            gone,
            at,
            writes: BTreeSet::from([name.text.clone()]),
            with: BTreeSet::new(),
        });
        let commands = Sought::of_commands(&commands, &before, &after);
        let too_many = commands.is_err().then_some(TooManyNames::Commands);
        let plain: Vec<_> = plain.collect();
        if plain.iter().map(Sought::takes).sum::<usize>() > SOUGHT {
            return Ok(files(Found::NONE));
        }
        let mut sought: Vec<_> = commands
            .unwrap_or_default()
            .into_iter()
            .chain(plain)
            .collect();
        sought.sort_by_key(|one| one.name);
        let used = self.search(&sought, runner)?;
        Ok(files(used.map_or(Found::NONE, |used| Found {
            used,
            too_many,
            ..Found::default()
        })))
    }

    /// The files of code that the change touches, `tests` aside: those in Rust, then those in another language.
    fn changed(
        &self,
        own: Repository<'_>,
        tests: &TestFiles,
    ) -> Result<(Vec<Touched>, Vec<String>), RunError> {
        let (base, head) = (self.base.as_str(), self.head.as_str());
        let args = ["diff", "--name-status", "--no-renames", "-z", base, head];
        let told = own.git("the changed files", &args)?;
        // A letter for what became of a file, then its name.
        let mut parts = told.split_terminator('\0');
        let files = iter::from_fn(|| parts.next().zip(parts.next()));
        let ending = |file: &str| {
            Path::new(file)
                .extension()
                .and_then(OsStr::to_str)
                .map(str::to_owned)
        };
        let (mut rust, mut other) = (Vec::new(), Vec::new());
        for (became, file) in files.filter(|(_, file)| !tests.hold(file)) {
            match ending(file).as_deref() {
                Some("rs") => rust.push(Touched {
                    file: file.to_owned(),
                    stood: became != "A",
                    stands: became != "D",
                }),
                Some(ending) if OTHER_CODE.contains(&ending) => {
                    other.push(file.to_owned())
                }
                _ => {}
            }
        }
        Ok((rust, other))
    }

    /// Looks for all of `sought` with one git a repository; none where that is too much.
    fn search(
        &self,
        sought: &[Sought<'_>],
        runner: &dyn CommandRunner,
    ) -> Result<Option<Vec<Used>>, RunError> {
        let words: usize = sought
            .iter()
            .map(|one| one.writes.len() + one.with.len())
            .sum();
        let (mut compared, mut lines) = (COMPARED, LINES);
        let mut uses: Vec<Vec<Use>> = sought.iter().map(|_| Vec::new()).collect();
        let own = (None, self.clone, self.head.as_str());
        let beside = self.beside.iter();
        let beside = beside
            .map(|one| (Some(&one.repo), one.git_dir.as_path(), one.commit.as_str()));
        let writes: BTreeSet<&str> = sought
            .iter()
            .flat_map(|one| &one.writes)
            .map(String::as_str)
            .collect();
        for (repo, folder, commit) in [own]
            .into_iter()
            .chain(beside)
            .filter(|_| !writes.is_empty())
        {
            let mut args = vec!["grep", "-nIFz"];
            let context = format!("-B{ABOVE}");
            if sought.iter().any(|one| !one.with.is_empty()) {
                args.push(&context);
            }
            args.extend(writes.iter().flat_map(|text| ["-e", text]));
            args.extend([commit, "--", "."]);
            let passed_over = PASSED_OVER.map(|glob| format!(":(exclude){glob}"));
            args.extend(passed_over.iter().map(String::as_str));
            let printed = match (Repository { folder, runner })
                .git("the lines that hold a changed name", &args)
            {
                Err(RunError::TooMuch { .. }) => return Ok(None),
                printed => printed?,
            };
            // The lines that the next one goes on from, with its file and its number.
            let (mut above, mut next) = (VecDeque::new(), None);
            for line in printed.lines() {
                // `<commit>:<file>`, the line's number and its text, a zero byte between each two.
                let mut told = line.splitn(3, '\0');
                let file = told
                    .next()
                    .and_then(|named| named.strip_prefix(commit)?.strip_prefix(':'));
                let number = told.next().and_then(|number| number.parse::<u32>().ok());
                let (Some(file), Some(number), Some(text)) = (file, number, told.next())
                else {
                    continue;
                };
                if self.past.holds(file) {
                    continue;
                }
                if next != Some((file, number)) {
                    above.clear();
                }
                above.truncate(ABOVE);
                above.push_front(text);
                let read: usize = above.iter().map(|line| 1 + line.len()).sum();
                let Some(left) = compared.checked_sub(read.saturating_mul(words)) else {
                    return Ok(None);
                };
                compared = left;
                for (one, uses) in sought.iter().zip(&mut uses) {
                    if one.stands_in(text, &above) {
                        let Some(left) = lines.checked_sub(1) else {
                            return Ok(None);
                        };
                        lines = left;
                        uses.push(Use {
                            repo: repo.cloned(),
                            at: Place {
                                file: file.to_owned(),
                                line: number,
                            },
                            text: text.trim().chars().take(SHOWN).collect(),
                        });
                    }
                }
                next = text
                    .trim_end()
                    .ends_with('\\')
                    .then_some((file, number + 1));
            }
        }
        let all = sought.iter().zip(uses).filter(|(_, uses)| !uses.is_empty());
        let used = all.map(|(one, uses)| Used {
            kind: one.name.kind,
            name: one.name.text.clone(),
            of: one.name.of.name.clone(),
            gone: one.gone,
            at: one.at.clone(),
            uses,
        });
        Ok(Some(used.collect()))
    }
}

impl<'n> Sought<'n> {
    /// Those of the commands and options `altered`, each with whether it is gone and where it is declared: what is left of
    /// it, by the files `before` and `after` the change that declare commands.
    fn of_commands(
        altered: &[(&'n Name, bool, &'n Place)],
        before: &Names,
        after: &Names,
    ) -> Result<Vec<Sought<'n>>, TooMany> {
        let (before, after) = (before.commands()?, after.commands()?);
        let (mut left, mut looks) = (SOUGHT, LOOKS);
        let mut sought = Vec::new();
        for &(name, gone, at) in altered {
            looks = looks
                .checked_sub(before.looks(name, &after))
                .ok_or(TooMany)?;
            // The code of a command that moved to another type is the same command.
            let after = gone.then_some(&after);
            let found = match name.kind {
                NameKind::Command => before
                    .commands(name, after)
                    .map(|writes| (writes, BTreeSet::new())),
                _ => before
                    .option(name, after)
                    .map(|with| (BTreeSet::from([name.text.clone()]), with)),
            };
            let Some((writes, with)) = found else {
                continue
            };
            let one = Sought {
                name,
                gone,
                at,
                writes,
                with,
            };
            left = left.checked_sub(one.takes()).ok_or(TooMany)?;
            sought.push(one);
        }
        Ok(sought)
    }

    /// How many bytes it takes to look for it.
    fn takes(&self) -> usize {
        let words = self.writes.iter().chain(&self.with);
        words.map(|word| ARGUMENT + word.len()).sum()
    }

    /// Whether the line `text` uses it; `call` holds that line and those above that it goes on from.
    fn stands_in(&self, text: &str, call: &VecDeque<&str>) -> bool {
        self.writes.iter().any(|name| holds(text, name))
            && (self.with.is_empty()
                || self
                    .with
                    .iter()
                    .any(|word| call.iter().any(|line| holds(line, word))))
    }
}

/// Whether `text` holds `name`, and not as a part of a longer one.
fn holds(text: &str, name: &str) -> bool {
    let part = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-');
    text.match_indices(name).any(|(at, _)| {
        let (before, rest) = text.split_at(at);
        let after = rest.strip_prefix(name).unwrap_or_default();
        !before.ends_with(part) && !after.starts_with(part)
    })
}
