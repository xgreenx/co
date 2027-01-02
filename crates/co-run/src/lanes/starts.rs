//! The programs that `co <name>` starts with the words behind the name: the rows of `starts.toml`, those of `[start]` in
//! `lanes.toml`, and what guards them.

use std::{
    borrow::Borrow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter,
    path::Path,
    sync::LazyLock,
};

use serde::Deserialize;

use super::{
    CommandLine as _,
    Lanes,
};

/// The rows that co ships.
#[expect(
    clippy::expect_used,
    reason = "each test of a started program reads the file, which no user can change"
)]
static SHIPPED: LazyLock<Shipped> = LazyLock::new(|| {
    toml::from_str(include_str!("starts.toml")).expect("the file of this folder reads")
});

/// The words that ask a program for its help.
const HELP: [&str; 2] = ["--help", "-h"];

/// The options that ask the program alone for its version or its list of commands; behind a command they may be its
/// own, as `cargo install --version` names the version to build.
const ALONE: [&str; 3] = ["--version", "-V", "--list"];

/// The file beside this one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    start: BTreeMap<ProgramName, Start>,
    guard: BTreeMap<String, Guard>,
}

/// The name behind `co`: a plain file name, since a stand-in on PATH bears it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct ProgramName(String);

/// Why a text is no name of a program.
#[derive(Debug, thiserror::Error)]
#[error(
    "`{0}` names no program: a name is a plain file name and begins with a letter or a digit"
)]
pub struct NoProgramName(String);

impl TryFrom<String> for ProgramName {
    type Error = NoProgramName;

    fn try_from(name: String) -> Result<ProgramName, NoProgramName> {
        let plain = |c: char| c.is_ascii_alphanumeric() || ['-', '_', '.'].contains(&c);
        match name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name.chars().all(plain)
        {
            true => Ok(ProgramName(name)),
            false => Err(NoProgramName(name)),
        }
    }
}

impl Borrow<str> for ProgramName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProgramName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The program that is started and the words before its own.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<String>")]
struct Starter(Vec<String>);

/// A row that starts nothing.
#[derive(Debug, thiserror::Error)]
#[error("it names no program to start")]
struct NoStarter;

impl TryFrom<Vec<String>> for Starter {
    type Error = NoStarter;

    fn try_from(words: Vec<String>) -> Result<Starter, NoStarter> {
        match words.first().is_some_and(|program| !program.is_empty()) {
            true => Ok(Starter(words)),
            false => Err(NoStarter),
        }
    }
}

/// How a program starts, and which of its commands start at once: `starts.toml` says what each key means.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    start: Starter,
    here: Option<Starter>,
    #[serde(default)]
    light: Vec<String>,
    #[serde(default)]
    options_after: bool,
    #[serde(default)]
    instead: BTreeMap<String, String>,
    #[serde(default)]
    aliases: BTreeMap<String, String>,
    #[serde(default)]
    valued: Vec<String>,
    #[serde(default)]
    rest_as_typed: bool,
}

/// What a program may not do for a member.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Guard {
    /// The refusal is a hint to the member; what stops a publish is that no member's settings or folders hold the owner's
    /// token.
    owners: Vec<String>,
    past_clone: BTreeMap<String, Vec<String>>,
}

/// Where a light command's program comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The daemon's copy of the folder's toolchain, which reads a `+toolchain` before its command.
    Cargo,
    /// The daemon's copy of forge.
    Forge,
    /// PATH, past the stand-ins.
    Path,
}

impl Start {
    /// Where its program comes from.
    pub fn source(&self) -> Source {
        match self.start.0.as_slice() {
            [program] if program == "cargo" => Source::Cargo,
            [program] if program == "forge" => Source::Forge,
            _ => Source::Path,
        }
    }

    /// Whether `here` is never read, since a copy of the daemon's starts in its place.
    pub fn is_here_unread(&self) -> bool {
        self.here.is_some() && self.source() != Source::Path
    }

    /// Whether what the queue doesn't start runs as it is typed.
    pub fn runs_rest_as_typed(&self) -> bool {
        self.rest_as_typed
    }

    /// Its commands and options that start at once.
    pub fn light(&self) -> &[String] {
        &self.light
    }

    /// Whether `line`, a program's name and its own words, asks for what starts at once: its help, or with no command a
    /// version, a list or an option that `light` names.
    fn asks(&self, line: &[String]) -> bool {
        let verb = self.verb_at(line);
        let is_light = |word: &str| {
            let option = word.split_once('=').map_or(word, |(option, _)| option);
            word.starts_with('-') && self.light.iter().any(|light| light == option)
        };
        let own = line.iter().enumerate().skip(1);
        own.take_while(|(_, word)| *word != "--")
            .any(|(at, word)| match verb {
                Some(verb) => {
                    HELP.contains(&word.as_str()) && (self.options_after || at < verb)
                }
                None => {
                    HELP.contains(&word.as_str())
                        || ALONE.contains(&word.as_str())
                        || is_light(word)
                }
            })
    }

    /// Where the program's command stands in `line`, its name and its own words.
    fn verb_at(&self, line: &[String]) -> Option<usize> {
        let valued: Vec<&str> = self.valued.iter().map(String::as_str).collect();
        line.verb_at(&valued)
    }

    /// Each word that starts it, now or in the queue.
    fn words(&self) -> impl Iterator<Item = &str> {
        let here = self.here.iter().flat_map(|here| &here.0);
        self.start.0.iter().chain(here).map(String::as_str)
    }

    /// The names by which it is guarded as the row of `name`: that one, and the file's of each word that starts it. In small
    /// letters, since the file system of macOS finds a program by a name in capitals too.
    fn guarded_as(&self, name: &ProgramName) -> BTreeSet<String> {
        let words = iter::once(name.borrow()).chain(self.words());
        let files = words.filter_map(|word| Path::new(word).file_name()?.to_str());
        files.map(str::to_ascii_lowercase).collect()
    }
}

/// A program that `co` starts, with what guards it.
#[derive(Clone, Debug)]
pub struct Started<'l> {
    name: &'l str,
    row: &'l Start,
    guards: Vec<&'l Guard>,
}

/// What a program's words ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Its command as it is typed; none where the words are options alone.
    typed: Option<String>,
    /// The command by its long name.
    pub verb: Option<String>,
    /// The toolchain that rustup reads, as `+nightly`.
    pub toolchain: Option<String>,
    /// The whole command with the words that start the program. Its command goes first and the options after it, as the
    /// queue's list names commands, where the program reads both alike.
    pub command: Vec<String>,
    /// Whether they ask for its help, or with no command for a version, a list or a light option.
    asks: bool,
}

impl Asked {
    /// The command as the queue's list judges it: without the toolchain that rustup reads.
    pub fn judged(&self) -> Vec<String> {
        let of_rustup = |word: &&String| Some(*word) != self.toolchain.as_ref();
        self.command.iter().filter(of_rustup).cloned().collect()
    }

    /// The command as it is typed and by its long name; none where the words are options alone.
    pub fn words(&self) -> Vec<&str> {
        let words = [&self.verb, &self.typed].into_iter().flatten();
        words.map(String::as_str).collect()
    }

    /// The first word before a `--` that gives one of `options`.
    pub fn option<S: AsRef<str>>(&self, options: &[S]) -> Option<&str> {
        // A short option takes its value right after it too, as `-C../other`.
        let gives = |word: &str, option: &str| {
            word.strip_prefix(option).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with('=') || !option.starts_with("--")
            })
        };
        let own = self.command.iter().take_while(|word| *word != "--");
        own.map(String::as_str)
            .find(|word| options.iter().any(|option| gives(word, option.as_ref())))
    }
}

impl<'l> Started<'l> {
    /// Its name behind `co`.
    pub fn name(&self) -> &'l str {
        self.name
    }

    /// Its row.
    pub fn row(&self) -> &'l Start {
        self.row
    }

    /// The program that starts at once, and the words before its own.
    pub fn here(&self) -> (&'l str, &'l [String]) {
        let Starter(words) = self.row.here.as_ref().unwrap_or(&self.row.start);
        // A starter has a first word.
        words
            .split_first()
            .map_or((self.name, &[]), |(first, before)| (first.as_str(), before))
    }

    /// What `words` ask for, read as the program reads them.
    pub fn asked(&self, words: &[String]) -> Asked {
        let is_toolchain =
            |word: &&String| self.row.source() == Source::Cargo && word.starts_with('+');
        let toolchain = words.iter().find(is_toolchain).cloned();
        let own = words.iter().filter(|word| !is_toolchain(word)).cloned();
        let mut line: Vec<String> = iter::once(self.name.to_owned()).chain(own).collect();
        let asks = self.row.asks(&line);
        let at = self.row.verb_at(&line);
        let typed = at.map(|at| line[at].clone());
        let long = |typed: &String| self.row.aliases.get(typed).unwrap_or(typed).clone();
        let verb = typed.as_ref().map(long);
        if let (Some(at), Some(verb)) = (at, &verb) {
            line[at].clone_from(verb);
            if self.row.options_after {
                line[1..=at].rotate_right(1);
            }
        }
        let started = self.row.start.0.iter().cloned();
        let own = line.into_iter().skip(1);
        Asked {
            command: started.chain(toolchain.clone()).chain(own).collect(),
            typed,
            verb,
            toolchain,
            asks,
        }
    }

    /// Whether `asked` starts at once where the queue doesn't start it.
    pub fn is_light(&self, asked: &Asked) -> bool {
        asked.asks
            || asked
                .verb
                .as_ref()
                .is_some_and(|verb| self.row.light.contains(verb))
    }

    /// The word of `asked` by which it acts in the owner's name.
    pub fn owners<'a>(&'a self, asked: &'a Asked) -> Option<&'a str> {
        let is_owners = |verb: &&str| {
            let mut owners = self.guards.iter().flat_map(|guard| &guard.owners);
            owners.any(|owners| owners == verb)
        };
        self.verbs(asked).find(is_owners)
    }

    /// The command of `asked` and its first word that points it past the clone it starts in.
    pub fn past_clone<'a>(&'a self, asked: &'a Asked) -> Option<(&'a str, &'a str)> {
        self.verbs(asked).find_map(|verb| {
            let past = self
                .guards
                .iter()
                .filter_map(|guard| guard.past_clone.get(verb));
            let past: Vec<&String> = past.flatten().collect();
            Some((verb, asked.option(&past)?))
        })
    }

    /// Where a member goes instead of `asked`, which is neither light nor started by the queue.
    pub fn instead(&self, asked: &Asked) -> Option<&'l str> {
        self.row
            .instead
            .get(asked.verb.as_ref()?)
            .map(String::as_str)
    }

    /// Each word that may be the command of `asked`: as it is typed, by its long name, and what starts the program.
    fn verbs<'a>(&'a self, asked: &'a Asked) -> impl Iterator<Item = &'a str> {
        asked.words().into_iter().chain(self.row.words())
    }
}

impl Lanes {
    /// The program that `co <name>` starts, by the settings' row or else the shipped one.
    pub fn started(&self, name: &str) -> Option<Started<'_>> {
        let row = self.start.get_key_value(name);
        let (name, row) = row.or_else(|| SHIPPED.start.get_key_value(name))?;
        let guarded = row.guarded_as(name);
        let guards = guarded
            .iter()
            .flat_map(|name| [SHIPPED.guard.get(name), self.guard.get(name)]);
        Some(Started {
            name: name.borrow(),
            row,
            guards: guards.flatten().collect(),
        })
    }

    /// The programs that the settings name, each with its row.
    pub fn own_programs(&self) -> impl Iterator<Item = (&ProgramName, &Start)> {
        self.start.iter()
    }

    /// Every program that `co <name>` starts, the settings' row in place of the shipped one.
    fn programs_started(&self) -> impl Iterator<Item = (&ProgramName, &Start)> {
        let shipped = SHIPPED.start.iter();
        self.own_programs()
            .chain(shipped.filter(|(name, _)| !self.start.contains_key(*name)))
    }

    /// The names of `[guard]` in the settings that no started program goes by, so that they guard nothing.
    pub fn idle_guards(&self) -> impl Iterator<Item = &str> {
        let programs = self.programs_started();
        let met: BTreeSet<String> = programs
            .flat_map(|(name, row)| row.guarded_as(name))
            .collect();
        let names = self.guard.keys().map(String::as_str);
        names.filter(move |name| !met.contains(*name))
    }

    /// The names of the programs that co ships a row of.
    pub fn shipped_programs() -> impl Iterator<Item = &'static str> {
        SHIPPED.start.keys().map(Borrow::borrow)
    }

    /// `command` without the options before the program's own command, by each row that starts it and runs the rest as it is
    /// typed.
    pub(crate) fn without_options<'c>(
        &'c self,
        command: &'c [String],
    ) -> impl Iterator<Item = Vec<String>> + 'c {
        let rows = self.programs_started().map(|(_, row)| row);
        let rows =
            rows.filter(|row| row.rest_as_typed && command.starts_with(&row.start.0));
        rows.filter_map(|row| {
            let (before, _) = command.split_at(row.start.0.len());
            let own = &command[before.len() - 1..];
            let at = row.verb_at(own)?;
            Some([before, &own[at..]].concat())
        })
    }

    /// Whether `command` asks for its help, its version or a list, or by its row for what starts at once.
    pub(crate) fn asks(&self, command: &[String]) -> bool {
        let rows = self.programs_started().map(|(_, row)| row);
        let rows: Vec<&Start> = rows
            .filter(|row| command.starts_with(&row.start.0))
            .collect();
        let reads = |row: &&Start| row.options_after || row.rest_as_typed;
        let anywhere = rows.is_empty() || rows.iter().any(reads);
        let mut own = command.iter().take_while(|word| *word != "--");
        let asks = |word: &str| HELP.contains(&word) || ALONE.contains(&word);
        anywhere && own.any(|word| asks(word))
            || rows
                .iter()
                .any(|row| row.asks(&command[row.start.0.len() - 1..]))
    }
}
