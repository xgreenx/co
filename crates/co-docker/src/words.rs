//! Docker's own words, as a member types them: whether they start a container, what they mount, and the words that say
//! whose a container is.

use std::{
    fmt,
    path::{
        Path,
        PathBuf,
        absolute,
    },
};

use crate::{
    leftovers::Labels,
    rules::{
        DockerRules,
        Mount,
    },
};

/// Docker's options before its command that lead to another Docker, or to other settings than the machine's.
const ELSEWHERE: [&str; 10] = [
    "--config",
    "--context",
    "--host",
    "--tls",
    "--tlscacert",
    "--tlscert",
    "--tlskey",
    "--tlsverify",
    "-H",
    "-c",
];
/// The other ones that take the next word as their value.
const LEVEL: [&str; 2] = ["--log-level", "-l"];
/// The name of Docker's own socket.
const SOCKET: &str = "docker.sock";

/// Docker's words, without its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockerWords(pub Vec<String>);

/// Whose container one is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starter {
    /// The member that starts it.
    pub member: String,
    /// The task it is for; none where the member has none in hand.
    pub task: Option<String>,
    /// What no other start of the member has, so that two containers get two names.
    pub start: String,
}

/// Where a container stands on this computer.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    /// What containers see.
    pub rules: &'a DockerRules,
    /// The account's home.
    pub home: &'a Path,
    /// The folder the words are typed in.
    pub folder: &'a Path,
}

/// Why docker does not get the words.
#[derive(Debug, thiserror::Error)]
pub enum NotForDocker {
    /// They name another Docker.
    #[error(
        "`{0}` leads to another Docker than the machine that members hold: leave it out"
    )]
    Elsewhere(String),
    /// They give the container Docker's own socket.
    #[error(
        "a container with Docker's own socket starts others that say of nobody whose they are: leave `{0}` out"
    )]
    Socket(String),
    /// They mount what no container sees.
    #[error("`{named}` is in no folder that containers see, so this one would find it empty. They see {}", Seen(.seen))]
    NotSeen {
        /// The folder or file, as the words name it.
        named: String,
        /// The folders that containers see.
        seen: Vec<Mount>,
    },
    /// They mount to write what containers only read.
    #[error("containers only read `{0}`: mount it with `ro`")]
    ReadOnly(String),
}

struct Seen<'a>(&'a [Mount]);

impl fmt::Display for Seen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            [] => f.write_str("none of this computer"),
            seen => f.write_str(
                &seen
                    .iter()
                    .map(Mount::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        }
    }
}

impl DockerWords {
    /// Where the words that follow `run` or `create` begin; none where they start no container.
    pub fn starts(&self) -> Option<usize> {
        let mut words = self.0.iter().zip(1..);
        loop {
            let (word, next) = words.next()?;
            match word.as_str() {
                "container" => {}
                "run" | "create" => return Some(next),
                option if LEVEL.contains(&option) => drop(words.next()?),
                option if option.starts_with('-') => {}
                _ => return None,
            }
        }
    }

    /// They with the name and the labels of `starter` right behind `run` or `create`. Docker takes the last of two names,
    /// and the last of two values of a label, so what the words themselves say holds.
    pub fn of_member(
        mut self,
        starter: &Starter,
        labels: Option<&Labels>,
    ) -> DockerWords {
        if let Some(at) = self.starts() {
            self.0.splice(at..at, starter.words(labels));
        }
        self
    }

    /// Refuses an option before the command that leads to another Docker.
    pub fn here(&self) -> Result<(), NotForDocker> {
        let mut words = self.0.iter();
        while let Some(word) = words.next().filter(|word| word.starts_with('-')) {
            let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
            // A value may stand in the word of a letter, as in `-Htcp://yard`.
            let letter = name.get(..2).filter(|letter| *letter != "--");
            if ELSEWHERE.contains(&letter.unwrap_or(name)) {
                return Err(NotForDocker::Elsewhere(word.clone()));
            }
            if LEVEL.contains(&word.as_str()) {
                words.next();
            }
        }
        Ok(())
    }

    /// Refuses what a container of theirs may not mount on `ground`, by the `options` that docker lists.
    pub fn mounts(
        &self,
        options: &RunOptions,
        ground: &Ground<'_>,
    ) -> Result<(), NotForDocker> {
        let real = |path: &Path| {
            let real = path.canonicalize().or_else(|_| absolute(path));
            real.unwrap_or_else(|_| path.to_owned())
        };
        let mounts = ground.rules.mounts.iter();
        let seen: Vec<(PathBuf, &Mount)> = mounts
            .map(|mount| (real(&ground.home.join(mount.path.as_path())), mount))
            .collect();
        let words = self.0.iter().skip(self.starts().unwrap_or(self.0.len()));
        for Given { name, value } in options.given(words) {
            if name == "--use-api-socket" && value != Some("false") {
                return Err(NotForDocker::Socket(name.to_owned()));
            }
            let bound = match (name, value) {
                ("--volume" | "v", Some(value)) => Bound::of_volume(value),
                ("--mount", Some(value)) => Bound::of_mount(value),
                _ => None,
            };
            let Some(Bound { source, reads }) = bound else {
                continue
            };
            if Path::new(source)
                .file_name()
                .is_some_and(|name| name == SOCKET)
            {
                return Err(NotForDocker::Socket(source.to_owned()));
            }
            let path = real(&ground.folder.join(source));
            match seen.iter().find(|(mount, _)| path.starts_with(mount)) {
                None => {
                    return Err(NotForDocker::NotSeen {
                        named: source.to_owned(),
                        seen: ground.rules.mounts.clone(),
                    });
                }
                Some((_, mount)) if !mount.writable && !reads => {
                    return Err(NotForDocker::ReadOnly(source.to_owned()))
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

/// A folder or file of this computer that a container gets.
struct Bound<'w> {
    source: &'w str,
    /// Whether the container only reads it.
    reads: bool,
}

impl<'w> Bound<'w> {
    /// That of `--volume`; none for a volume, which Docker keeps itself.
    fn of_volume(value: &'w str) -> Option<Bound<'w>> {
        let mut parts = value.split(':');
        let source = parts
            .next()
            .filter(|source| source.starts_with(['/', '.', '~']))?;
        parts.next()?;
        let reads = parts
            .next()
            .is_some_and(|how| how.split(',').any(|how| how == "ro"));
        Some(Bound { source, reads })
    }

    /// That of `--mount`; none for one that binds nothing.
    fn of_mount(value: &'w str) -> Option<Bound<'w>> {
        let pairs = || {
            value
                .split(',')
                .map(|pair| pair.split_once('=').unwrap_or((pair, "true")))
        };
        let of = |names: [&str; 2]| {
            pairs()
                .find(|(name, _)| names.contains(name))
                .map(|(_, value)| value)
        };
        of(["type", "type"]).filter(|kind| *kind == "bind")?;
        Some(Bound {
            source: of(["source", "src"])?,
            reads: of(["readonly", "ro"])
                .is_some_and(|reads| ["true", "1"].contains(&reads)),
        })
    }
}

/// The options of docker's `run` that take no value, as its own help lists them: `create` has the same but for some of
/// these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOptions {
    /// By their long names, with the dashes.
    bare: Vec<String>,
    /// By their letters.
    letters: String,
}

/// One option that the words give.
struct Given<'w> {
    /// Its long name with the dashes, or its letter.
    name: &'w str,
    value: Option<&'w str>,
}

impl RunOptions {
    /// Those that `help`, what `docker run --help` prints, lists. An option that takes a value has its kind behind its
    /// name, such as `--volume list`; two spaces or the line's end follow the name of one that takes none.
    pub fn of(help: &str) -> RunOptions {
        let mut options = RunOptions {
            bare: Vec::new(),
            letters: String::new(),
        };
        for line in help.lines() {
            let line = line.trim();
            let (letter, long) = match line.split_once(", ") {
                Some((letter, long)) if letter.len() == 2 && letter.starts_with('-') => {
                    (letter.get(1..), long)
                }
                _ => (None, line),
            };
            let name = long.split_once("  ").map_or(long, |(name, _)| name);
            if name.starts_with("--") && !name.contains(' ') {
                options.bare.push(name.to_owned());
                options.letters.extend(letter);
            }
        }
        options
    }

    /// The options at the front of `words`, up to the image.
    fn given<'w>(&self, words: impl Iterator<Item = &'w String>) -> Vec<Given<'w>> {
        let mut words = words.map(String::as_str);
        let mut given = Vec::new();
        while let Some(word) = words.next() {
            let (name, value, takes) = match word.strip_prefix("--") {
                // What follows is the image and its own words.
                Some("") => break,
                Some(_) => match word.split_once('=') {
                    Some((name, value)) => (name, Some(value), false),
                    None => (word, None, !self.bare.iter().any(|bare| bare == word)),
                },
                // Of letters written together, as in `-itv /data:/data`, only the last can take a value.
                None if word.len() > 1 && word.starts_with('-') => {
                    let rest = word
                        .trim_start_matches('-')
                        .trim_start_matches(|letter| self.letters.contains(letter));
                    let (letter, value) =
                        rest.split_at(rest.chars().next().map_or(0, char::len_utf8));
                    let value = value.strip_prefix('=').unwrap_or(value);
                    let value = (!value.is_empty()).then_some(value);
                    (letter, value, !letter.is_empty() && value.is_none())
                }
                None => break,
            };
            let value = if takes { words.next() } else { value };
            given.push(Given { name, value });
        }
        given
    }
}

impl Starter {
    fn words(&self, labels: Option<&Labels>) -> Vec<String> {
        let Starter {
            member,
            task,
            start,
        } = self;
        let name = match task {
            Some(task) => format!("{member}-{task}-{start}"),
            None => format!("{member}-{start}"),
        };
        let mut words = vec!["--name".to_owned(), name];
        let test_of = labels.and_then(|labels| Some((&labels.test_of, task.as_ref()?)));
        let by = labels.and_then(|labels| Some((labels.member.as_ref()?, member)));
        for (label, value) in test_of.into_iter().chain(by) {
            words.extend(["--label".to_owned(), format!("{label}={value}")]);
        }
        words
    }
}
