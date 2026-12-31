//! The search for this company in what strangers may read: a push, a text or a folder of code.
//!
//! A name is a word of `build/company.words`, but for a public repository's own. An id is a decision's, a task's or a
//! message's; an example has one digit after its zeros, `P-0001`. A credential is what a shape of `approvals.toml` finds.
//! In a test, an id, a session and a skill count nowhere; a path of a home counts everywhere. A made-up credential that
//! `names.toml` marks by the sum of its lines counts nowhere in what a run takes to the company's own machine.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    ffi::OsStr,
    fmt,
    fs::{
        self,
        FileType,
    },
    io,
    iter,
    ops::RangeInclusive,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use co_core::{
    Build,
    ConfigError,
    Env,
    Home,
    IfThere as _,
    Refuses,
    Repo,
    RunError,
    company::{
        BOT_LOGIN,
        PUBLIC_REPOSITORIES,
    },
    pattern,
};
use regex::{
    Match,
    Regex,
};
use serde::Deserialize;
use sha1::{
    Digest as _,
    Sha1,
};
use thiserror::Error;

mod credentials;
mod made_up;
mod push;
mod shapes;

use credentials::Credentials;
use made_up::{
    LinesSum,
    MadeUp,
};
use push::Git;
use shapes::Shape;

/// The words that name the company, a pattern a line.
const WORDS: &str = "company.words";
/// The files of others whose own words may read as a name, and what to write in place of a word.
const SETTINGS: &str = "names.toml";
/// The folders a build fills, which git never sends.
const BUILT: [&str; 2] = ["target", "node_modules"];
/// GitHub's own address, and what each private one there ends with.
const GITHUB: &str = "noreply@github.com";
const PRIVATE: &str = "@users.noreply.github.com";

/// A line's end as JSON and code write it: its last letter is no part of the word after it.
static ESCAPE: LazyLock<Regex> = pattern!(r"\\(?:[nrt]|u[0-9a-fA-F]{4})");
/// A line that signs a text.
static SIGNED: LazyLock<Regex> =
    pattern!(r"^(?i:[\w-]+-by): (?<name>[^<>]*)<(?<address>[^<>]*)>$");
/// A test's file, or a sample of the page's answers.
static TESTS: LazyLock<Regex> =
    pattern!(r"(?:^|/)(?:tests/|answers/[\p{L}\p{N}_.]+\.json$)");
/// The name `co` gives a member, `ada-1`.
static MEMBER: LazyLock<Regex> = pattern!(r"^[a-z]+-\d+$");

/// Why nothing was searched.
#[derive(Debug, Error)]
pub enum NamesError {
    /// A setting that does not read.
    #[error("nothing was searched: {0}")]
    Settings(#[from] ConfigError),
    /// No word names the company, or a line would match every text.
    #[error(
        "nothing was searched: {WORDS} is empty, or holds a line that is blank or matches the empty text"
    )]
    NoWords,
    /// The words make no pattern.
    #[error("nothing was searched: {WORDS}: {0}")]
    Words(regex::Error),
    /// A file or folder that does not read.
    #[error("nothing was searched: {}: {source}", path.display())]
    Read {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// git gave no answer.
    #[error("nothing was searched: {0}")]
    Git(#[from] RunError),
    /// git's answer, or its line to the hook, has another shape.
    #[error("nothing was searched: git's {0} does not read")]
    Shape(&'static str),
}

impl NamesError {
    fn read(path: &Path) -> impl FnOnce(io::Error) -> NamesError {
        let path = path.to_owned();
        move |source| NamesError::Read { path, source }
    }
}

impl Refuses for NamesError {}

/// `names.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamesFile {
    #[serde(default)]
    outside: Vec<Outside>,
    #[serde(default)]
    instead: BTreeMap<String, String>,
    #[serde(default)]
    made_up: Vec<MadeUp>,
}

impl NamesFile {
    /// That of `build`; an empty one where there is none.
    pub fn of(build: &Build) -> Result<NamesFile, ConfigError> {
        Ok(build.read_if_there(SETTINGS)?.unwrap_or_default())
    }
}

/// A file of others, known by its path and git's name for its bytes.
#[derive(Debug, Deserialize)]
struct Outside {
    path: String,
    blob: String,
}

impl Outside {
    /// git's name for a file's content.
    fn blob(held: &[u8]) -> String {
        let mut hash = Sha1::new();
        hash.update(format!("blob {}\0", held.len()));
        hash.update(held);
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// A name, an id, an address or a credential, and where it stands. A credential's or an address's own text is not told.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Found {
    place: String,
    what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum What {
    Word(String),
    WordInPath(String),
    /// The sum of its lines, where a mark may let it go.
    Credential(Option<LinesSum>),
    Address,
}

impl Found {
    /// Its word; none of a credential and an address.
    fn word(&self) -> Option<&str> {
        match &self.what {
            What::Word(word) | What::WordInPath(word) => Some(word),
            What::Credential(_) | What::Address => None,
        }
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.place)?;
        match &self.what {
            What::Word(word) => f.write_str(word),
            What::WordInPath(word) => write!(f, "{word}, in its name"),
            What::Credential(_) => f.write_str("a credential"),
            What::Address => f.write_str(
                "a mail address that is neither GitHub's private one nor the owner's",
            ),
        }
    }
}

/// Where strangers would read what was searched, and so what to do about a find.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going {
    /// Into a public repository, with a push.
    Pushed,
    /// Into a text, such as a pull request's.
    Said,
    /// Nowhere yet: a folder of the code.
    Kept,
}

impl Going {
    fn way(self) -> &'static str {
        match self {
            Going::Pushed => {
                "nothing was sent: what is pushed there is public. Change the commit itself, a later one does not hide it"
            }
            Going::Said => {
                "this text would be public. Say it without the word, the id or the credential"
            }
            Going::Kept => {
                "a word or an id above belongs in the company's own settings or records"
            }
        }
    }
}

/// Everything found, each place once, in the order read.
#[derive(Debug, Default)]
pub struct Finds {
    seen: HashSet<Found>,
    all: Vec<Found>,
}

impl Finds {
    fn add(&mut self, place: impl Into<String>, what: What) {
        let found = Found {
            place: place.into(),
            what,
        };
        if self.seen.insert(found.clone()) {
            self.all.push(found);
        }
    }

    /// Adds a credential that stands on `lines`, counted from 0, of what is told as `place`.
    fn add_credential(
        &mut self,
        place: &str,
        lines: &RangeInclusive<usize>,
        sum: Option<LinesSum>,
    ) {
        self.add(
            format!("{place}:{}", lines.start() + 1),
            What::Credential(sum),
        );
    }

    fn extend(&mut self, others: Finds) {
        for Found { place, what } in others.all {
            self.add(place, what);
        }
    }

    /// Those that stop a run from leaving for the company's own machine, the first few of them, and what lets a made-up
    /// credential go; none where nothing was found.
    pub fn stops(&self) -> Option<String> {
        const SHOWN: usize = 3;
        let shown = self.all.iter().take(SHOWN).map(|found| match &found.what {
            What::Credential(Some(sum)) => format!("{found}, lines = \"{sum}\""),
            _ => found.to_string(),
        });
        let mut told: Vec<String> = shown.collect();
        if self.all.len() > SHOWN {
            told.push(format!("and {} more", self.all.len() - SHOWN));
        }
        let marks = |found: &Found| matches!(found.what, What::Credential(Some(_)));
        if self.all.iter().any(marks) {
            told.push(MadeUp::HOW.to_owned());
        }
        (!told.is_empty()).then(|| told.join("\n"))
    }

    /// Whether nothing was found.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Whether somebody's own mail address is among them.
    fn address(&self) -> bool {
        self.all.iter().any(|found| found.what == What::Address)
    }

    /// Each word among them, one in a path too.
    fn words(&self) -> BTreeSet<&str> {
        self.all.iter().filter_map(Found::word).collect()
    }

    /// Those that are none of `words`.
    fn without(self, words: &HashSet<String>) -> Finds {
        let mut rest = Finds::default();
        for Found { place, what } in self
            .all
            .into_iter()
            .filter(|found| !found.word().is_some_and(|word| words.contains(word)))
        {
            rest.add(place, what);
        }
        rest
    }

    /// The credentials among them.
    fn credentials(mut self) -> Finds {
        self.all
            .retain(|found| matches!(found.what, What::Credential(_)));
        self
    }

    /// Whether `word` stands anywhere but in a path.
    fn holds(&self, word: &str) -> bool {
        self.all
            .iter()
            .any(|found| matches!(&found.what, What::Word(found) if found == word))
    }
}

impl fmt::Display for Finds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.all.iter().try_for_each(|found| writeln!(f, "{found}"))
    }
}

/// What counts in a line beside a path of a home, which always does.
#[derive(Clone, Copy, Debug)]
struct Counts {
    names: bool,
    /// Those of decisions, tasks, messages and sessions.
    ids: bool,
    skills: bool,
}

impl Counts {
    /// In a text that people read.
    const ALL: Counts = Counts {
        names: true,
        ids: true,
        skills: true,
    };
    /// The names alone.
    const NAMES: Counts = Counts {
        names: true,
        ids: false,
        skills: false,
    };
}

/// A file of the code.
struct File<'f> {
    /// Where it lies in its repository.
    path: &'f str,
    /// How it is told.
    place: Cow<'f, str>,
    /// Whether it is one of others, whose own words are no names.
    outside: bool,
    /// Whether a push sends it, where a skill's name counts too.
    sent: bool,
    text: Cow<'f, str>,
    /// What strangers read at its path already.
    public: Option<&'f str>,
    /// Whether a mark lets a credential in it go.
    marks: bool,
}

impl File<'_> {
    /// Whether strangers read its `lines`, counted from 0, at its path already, word for word and one behind the other.
    fn is_public(&self, lines: RangeInclusive<usize>) -> bool {
        let count = lines.end() - lines.start() + 1;
        let ours: Vec<&str> = self
            .text
            .split('\n')
            .skip(*lines.start())
            .take(count)
            .collect();
        self.public.is_some_and(|public| {
            let public: Vec<&str> = public.split('\n').collect();
            public.windows(count).any(|theirs| theirs == ours)
        })
    }
}

/// The names, shapes and addresses the search knows.
#[derive(Debug)]
pub struct Names {
    words: Regex,
    /// A public repository's own name, at the start of a text.
    public: Option<Regex>,
    credentials: Credentials,
    outside: Vec<Outside>,
    /// The lines on which a made-up credential stands.
    made_up: HashSet<LinesSum>,
    /// What to write in place of a word, by the word.
    instead: BTreeMap<String, String>,
    /// The company's skills whose names are no single word.
    skills: HashSet<String>,
    /// The owner's own address; none where git's settings hold none.
    owner: Option<String>,
    /// Who may make and sign a commit under a name of the company's: the owner and the App.
    signers: Vec<String>,
    /// How GitHub opens the title of a merge in a public repository; the branch's name follows.
    merge: Option<Regex>,
    git: Git,
}

impl Names {
    /// Those of the company of `build`, for the owner of `home`. git runs with the variables `env`.
    pub fn of(build: &Build, home: &Home, env: Env) -> Result<Names, NamesError> {
        let text = build.text(WORDS)?;
        let words: Vec<String> = text.lines().map(|word| format!("(?:{word})")).collect();
        let words = format!(
            r"(?:^|[^\p{{L}}\p{{N}}_])({})(?:[^\p{{L}}\p{{N}}_]|$)",
            words.join("|")
        );
        let every = |word: &str| {
            word.trim().is_empty() || Regex::new(word).is_ok_and(|word| word.is_match(""))
        };
        if text.is_empty() || text.lines().any(every) {
            return Err(NamesError::NoWords);
        }
        let public: Vec<String> = PUBLIC_REPOSITORIES
            .iter()
            .map(|repo| regex::escape(repo))
            .collect();
        let owners: BTreeSet<String> = PUBLIC_REPOSITORIES
            .iter()
            .filter_map(|repo| Some(regex::escape(repo.split_once('/')?.0)))
            .collect();
        let owners: Vec<String> = owners.into_iter().collect();
        let any = |of: &[String], pattern: String| {
            let pattern = (!of.is_empty()).then(|| Regex::new(&pattern));
            pattern.transpose().map_err(NamesError::Words)
        };
        let NamesFile {
            outside,
            instead,
            made_up,
        } = NamesFile::of(build)?;
        let git = Git::new(env);
        let mut signers: Vec<String> =
            BOT_LOGIN.get().map(str::to_owned).into_iter().collect();
        let [name, owner] = git.user()?;
        signers.extend(name);
        Ok(Names {
            words: Regex::new(&words).map_err(NamesError::Words)?,
            public: any(&public, format!(r"^(?i:{})(?:[^\w-]|$)", public.join("|")))?,
            merge: any(
                &owners,
                format!(r"^Merge pull request #\d+ from (?:{})/", owners.join("|")),
            )?,
            credentials: Credentials::of(build)?,
            outside,
            made_up: made_up.into_iter().map(|one| one.lines).collect(),
            instead,
            skills: Names::skills(home)?,
            owner,
            signers,
            git,
        })
    }

    /// The names of the skills under `home`; one of a single word is a word like any other.
    fn skills(home: &Home) -> Result<HashSet<String>, NamesError> {
        let path = home.claude_skills();
        let mut skills = HashSet::new();
        for folder in fs::read_dir(&path)
            .if_there()
            .map_err(NamesError::read(&path))?
            .into_iter()
            .flatten()
        {
            let folder = folder.map_err(NamesError::read(&path))?;
            let name = folder.file_name().to_string_lossy().into_owned();
            if name.contains('-') && folder.path().join("SKILL.md").is_file() {
                skills.insert(name);
            }
        }
        Ok(skills)
    }

    /// What its writer reads of `finds`: what to do, where each stands, and what to write in place of a word that
    /// `names.toml` has another for.
    pub fn told(&self, finds: &Finds, going: Going) -> String {
        let mut said = format!("{}\n{finds}", going.way());
        for (word, instead) in self.instead.iter().filter(|(word, _)| finds.holds(word)) {
            said.push_str(&format!("In place of `{word}` write {instead}.\n"));
        }
        if finds.address() {
            said.push_str("A contributor's commit goes in by their own request, or is made anew here.\n");
        }
        said.truncate(said.trim_end().len());
        said
    }

    /// What `text` holds, such as the title and body of a pull request.
    pub fn text(&self, text: &str) -> Finds {
        let mut finds = Finds::default();
        self.read_text("text", text, &mut finds);
        finds
    }

    /// The same of a text that goes onto a request of `repo`: that repository's own name is no secret there. Another one of its
    /// owner's that no stranger reads is found.
    pub fn text_on(&self, text: &str, repo: &Repo) -> Finds {
        let mut finds = self.text(text);
        let own: HashSet<String> = finds
            .words()
            .into_iter()
            .filter(|word| repo.as_str().contains(&word.to_lowercase()))
            .map(str::to_owned)
            .collect();
        finds = finds.without(&own);
        for (number, line) in (1..).zip(text.lines()) {
            let line = line.to_lowercase();
            for (at, start) in line.match_indices(repo.owner()) {
                let name = line[at + start.len()..].strip_prefix('/').unwrap_or("");
                let end =
                    name.find(|c: char| !(c.is_alphanumeric() || "-_.".contains(c)));
                let name = name[..end.unwrap_or(name.len())].trim_end_matches('.');
                let other = format!("{}/{name}", repo.owner());
                let is_secret = !name.is_empty()
                    && other != repo.as_str()
                    && !PUBLIC_REPOSITORIES
                        .iter()
                        .any(|one| one.eq_ignore_ascii_case(&other));
                if is_secret {
                    finds.add(format!("text:{number}"), What::Word(other));
                }
            }
        }
        finds
    }

    /// What the files below `root` hold, but for a build's folder, the packages a build brings and git's own. A skill's
    /// name counts in none: an older branch still holds one that the main branch has lost, and has to build.
    pub fn tree(&self, root: &Path) -> Result<Finds, NamesError> {
        let mut finds = Finds::default();
        let mut folders = vec![root.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).map_err(NamesError::read(&folder))? {
                let entry = entry.map_err(NamesError::read(&folder))?;
                let (path, name) = (entry.path(), entry.file_name());
                // `.git` is a file in a worktree and holds the path of its clone.
                if name == OsStr::new(".git") {
                    continue;
                }
                let kind = entry.file_type().map_err(NamesError::read(&path))?;
                if !kind.is_dir() {
                    self.read_kept(root, &path, kind, &mut finds)?;
                } else if !BUILT.iter().any(|built| name == OsStr::new(built)) {
                    folders.push(path);
                }
            }
        }
        Ok(finds)
    }

    /// The same for a clone whose settings others may have written: git starts no program that they name to fetch what it
    /// lacks.
    pub fn steady(self) -> Names {
        Names {
            git: self.git.steady(),
            ..self
        }
    }

    /// What the files at `paths` below `root` hold, counted as [`Names::tree`] counts them.
    pub fn files(
        &self,
        root: &Path,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Result<Finds, NamesError> {
        let mut finds = Finds::default();
        for path in paths {
            let path = root.join(path);
            let kind = fs::symlink_metadata(&path)
                .map_err(NamesError::read(&path))?
                .file_type();
            self.read_kept(root, &path, kind, &mut finds)?;
        }
        Ok(finds)
    }

    /// Searches the file of this `kind` at `path` below `root`.
    fn read_kept(
        &self,
        root: &Path,
        path: &Path,
        kind: FileType,
        finds: &mut Finds,
    ) -> Result<(), NamesError> {
        // git sends no pipe or socket, and a read of one waits.
        if !kind.is_file() && !kind.is_symlink() {
            return Ok(());
        }
        let held = match kind.is_symlink() {
            // git keeps a link as the path it names.
            true => {
                fs::read_link(path).map(|to| to.into_os_string().into_encoded_bytes())
            }
            false => fs::read(path),
        };
        let held = held.map_err(NamesError::read(path))?;
        let place = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
        let file = File {
            path: &place,
            place: Cow::Borrowed(&place),
            outside: self.outside(&place, || Outside::blob(&held)),
            sent: false,
            text: String::from_utf8_lossy(&held),
            public: None,
            marks: false,
        };
        self.read_file(&file, finds);
        Ok(())
    }

    /// Whether the file at `path`, whose bytes git names `blob`, is one of others.
    fn outside(&self, path: &str, blob: impl FnOnce() -> String) -> bool {
        let mut listed = self
            .outside
            .iter()
            .filter(|file| file.path == path)
            .peekable();
        listed.peek().is_some() && {
            let blob = blob();
            listed.any(|file| file.blob == blob)
        }
    }

    /// Each word of `line` that counts.
    fn words<'t>(&'t self, line: &'t str, counts: Counts) -> Vec<&'t str> {
        let mut words = Vec::new();
        if counts.names {
            let named = |found: Match<'_>| {
                let public = self.public.as_ref();
                !public.is_some_and(|public| public.is_match(&line[found.start()..]))
            };
            words.extend(self.words.taken(line, named));
        }
        words.extend(Shape::Home.all(line));
        if counts.ids {
            words.extend(Shape::Id.all(line));
            words.extend(Shape::Session.all(line));
        }
        if counts.skills {
            words.extend(
                Shape::Token
                    .all(line)
                    .filter(|word| self.skills.contains(*word)),
            );
        }
        words
    }

    /// Whether nothing but a name counts in `word`. A search for names finds a home too, and a line of the settings may match an
    /// id or a skill.
    fn is_name_alone(&self, word: &str) -> bool {
        let other = Counts {
            names: false,
            ..Counts::ALL
        };
        self.words(word, other).is_empty()
    }

    /// Takes the words of `line` into `finds`: as it stands, and as it reads once a program has turned its escapes into
    /// white space.
    fn read_line(&self, place: &str, line: &str, counts: Counts, finds: &mut Finds) {
        for said in readings(line) {
            for word in self.words(&said, counts) {
                finds.add(place, What::Word(word.to_owned()));
            }
        }
    }

    /// Takes what a file holds, but for what stands on lines that are public at its path.
    fn read_file(&self, file: &File<'_>, finds: &mut Finds) {
        let tests = TESTS.is_match(file.path);
        let counts = Counts {
            names: !file.outside,
            ids: !tests,
            skills: !tests && file.sent,
        };
        for (at, line) in file.text.lines().enumerate() {
            let mut held = Finds::default();
            let place = format!("{}:{}", file.place, at + 1);
            self.read_line(&place, line, counts, &mut held);
            if !held.is_empty() && !file.is_public(at..=at) {
                finds.extend(held);
            }
        }
        for lines in self.credentials(&file.text) {
            if file.is_public(lines.clone()) {
                continue;
            }
            // From the file's own lines: one of the readings has white space for what it escapes.
            let sum = file.marks.then(|| LinesSum::of(&file.text, &lines));
            if !sum.as_ref().is_some_and(|sum| self.made_up.contains(sum)) {
                finds.add_credential(&file.place, &lines, sum);
            }
        }
    }

    /// Takes the names in a file's own path.
    fn read_path(&self, path: &str, finds: &mut Finds) {
        for word in self.words(path, Counts::NAMES) {
            finds.add(path, What::WordInPath(word.to_owned()));
        }
    }

    /// Takes what a text that people read holds, but for the lines that sign it. In its first line an id counts loosely
    /// spelt too.
    fn read_text(&self, place: &str, text: &str, finds: &mut Finds) {
        for (number, line) in (1..).zip(text.lines()) {
            let place = format!("{place}:{number}");
            if let Some(signed) = SIGNED.captures(line.trim()) {
                self.read_person(&place, &signed["name"], &signed["address"], finds);
                continue;
            }
            self.read_line(&place, line, Counts::ALL, finds);
            if number == 1 {
                for word in Shape::LooseId.all(line) {
                    finds.add(place.as_str(), What::Word(word.to_owned()));
                }
            }
        }
        for lines in self.credentials(text) {
            finds.add_credential(place, &lines, None);
        }
    }

    /// Takes the name of the company's that a commit is made or signed under, and somebody's own mail address.
    fn read_person(&self, place: &str, name: &str, address: &str, finds: &mut Finds) {
        let name = name.trim();
        let owner = self.owner.as_deref() == Some(address);
        if MEMBER.is_match(name) {
            finds.add(place, What::Word(name.to_owned()));
        } else if !self.signers.iter().any(|signer| signer == name) {
            // A merge the owner makes on GitHub carries the name of their profile there.
            let counts = Counts {
                names: !owner,
                ..Counts::ALL
            };
            self.read_line(place, name, counts, finds);
        }
        if !owner && address != GITHUB && !address.ends_with(PRIVATE) {
            finds.add(place, What::Address);
        }
    }

    /// The lines of `text` that each credential stands on, counted from 0.
    fn credentials(&self, text: &str) -> Vec<RangeInclusive<usize>> {
        readings(text)
            .flat_map(|said| self.credentials.lines(&said).collect::<Vec<_>>())
            .collect()
    }
}

/// `text` as it stands, and with each escape as white space where it holds one.
fn readings(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    let read = ESCAPE.is_match(text).then(|| ESCAPE.replace_all(text, " "));
    iter::once(text.into()).chain(read)
}

/// What a pattern finds in a text.
trait Taken {
    /// Each match of the pattern's first group in `text` that `counts` takes; the search goes on right behind the start of
    /// one it doesn't. The pattern reads the signs beside the group too, and one sign may stand between two matches.
    fn taken<'t>(
        &'t self,
        text: &'t str,
        counts: impl Fn(Match<'t>) -> bool + 't,
    ) -> impl Iterator<Item = &'t str> + 't;
}

impl Taken for Regex {
    fn taken<'t>(
        &'t self,
        text: &'t str,
        counts: impl Fn(Match<'t>) -> bool + 't,
    ) -> impl Iterator<Item = &'t str> + 't {
        let mut at = 0;
        iter::from_fn(move || {
            while let Some(found) =
                self.captures_at(text, at).and_then(|read| read.get(1))
            {
                if counts(found) {
                    at = found.end();
                    return Some(found.as_str());
                }
                at = found.start()
                    + found.as_str().chars().next().map_or(1, char::len_utf8);
            }
            None
        })
    }
}
