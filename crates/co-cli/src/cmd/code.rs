//! `co code`: code by its name, its place or its text, from the daemon's index of the repository in this folder.

mod history;
pub(crate) mod tree;

use std::{
    borrow::Cow,
    cell::LazyCell,
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    env,
    fmt::{
        self,
        Write as _,
    },
    fs,
    ops::Range,
    path::{
        Component,
        Path,
        PathBuf,
    },
    process::ExitCode,
    str::FromStr,
};

use clap::Args;
use co_callers::{
    Around,
    Index,
    Listed,
    MOST_TEXT,
    Meant,
    Namer,
    Nearest,
    OnLines,
    Place,
    Shelf,
    TypePart,
    What,
    Written,
    is_script,
};
use co_core::{
    Ancestry as _,
    CodeAt,
    Done,
    GitDir,
    IfThere as _,
    Refusal,
    Refuses,
    Repo,
    Sha,
    ShortSha as _,
    SteadyGit,
    TestPath as _,
    WholeSteps,
    company::places,
};
use co_github::{
    GitHub as _,
    Source as Fetches,
};
use co_messages::queue::QueueCheck;
use co_review::{
    change::{
        AtHand,
        Checkout,
    },
    kept::{
        CodeAbove,
        CodeLook,
        Kept,
        List,
        Look,
    },
    reading::{
        Block,
        Blocks,
        ByName,
        Cuts as _,
        Level,
        Outside,
        Printed,
        Taken,
        Wanted,
    },
};
use co_run::{
    LentError,
    LentRepo,
};
use co_store::roster::Session;

use self::{
    history::{
        Histories,
        WithinLine as _,
    },
    tree::{
        Choice,
        Folder,
        Hit,
        Lines,
        Sought,
        Source,
        Tree,
        Typed as _,
        Within,
    },
};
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
        daemon::copies::StateCopies,
        doers::FetchesAs as _,
        hook::{
            answers::{
                Answers,
                Begins,
                FOLLOWS,
            },
            long::Whole,
            post::Conversation,
            seen::{
                LOOKS,
                Seen,
            },
        },
        msg::Print as _,
    },
};

/// The most items that a list names.
const LISTED: usize = 60;
/// The most items that the outline of a file names: a script that a program wrote holds thousands.
const OUTLINE: usize = 400;
/// The most lines of a file with code that is told by its text, and not by its outline.
const SHORT: usize = 400;
/// The most others of a name that stand beside the one that is printed.
const OTHERS: usize = 8;
/// The most bytes of code that stand whole around a line of it, where it is in no item or at the end of the lines asked for:
/// about 150 lines.
const NEW: usize = Outside::MOST;
/// The most bytes that one name or one text takes that stands in several places: all of their code, else a line for each.
const SEVERAL: usize = 8_000;
/// The most bytes that the other lines take which hold a name, behind its code: some 40 of them.
const ELSEWHERE: usize = 4_000;
/// The most signs of a line that holds a text.
const LINE: usize = 240;
/// The most files whose lines are counted that have none in an answer.
const COUNTED: usize = 20;
/// The most bytes that an answer takes before the functions of a text end, which nobody named.
const OF_TEXTS: usize = 28_000;
/// The bytes of a function's heads beside its code.
const HEADS: usize = 300;
/// The bytes of an answer that no list and no history takes.
const FRAME: usize = 1_000;

/// What stands behind code that is told without all that is around it.
const MORE: &str = "\n`--callers 1` prints the callers whole, and `--around` adds the types, the tests and what it calls.\n";

/// What stands before the places of a text.
const BY_LETTERS: &str = "\nThe lines told here were found by a search for letters, not by the compiler's facts, and so was the code \
                          below that is marked `by letters`.\n";

/// What stands before code of which some is left out.
const SPARED: &str = "\nCode that stands in this conversation above is only named here, as `still the same as above`, and of a list \
                      only what came and went is told. Of code that reads otherwise than above, `+` stands here and `-` stood there, by its \
                      number there, and a line without a sign you had not read. Did you not read it yourself, as a subagent, or does this go into a pipe? \
                      `--whole` prints all.\n";

/// `co code <name>…`
#[derive(Debug, Args)]
pub struct CodeArgs {
    /// A name by its last parts, such as `start` or `Duties::start`; a file, whole where it is short, and of a long one with
    /// code the outline; a line of one, as `src/duty.rs:40`; lines of one, as `src/duty.rs:40-90`; a folder, whose files are
    /// listed; or any other text, as it is written, or a choice such as `one|other`, each of which is told as a name where
    /// all are names, and which is read as `git grep -P` does else; where no line holds it so, in other letters and as a pattern.
    /// A name may be typed as code has it, as `fn start(`, `struct Duty`, `.start(` or `Kind::Push`. A name that is also a folder
    /// is the folder with a `/` at its end.
    /// Each of several at once comes whole, and where one output can't hold all, one command prints the others. A name and a
    /// single line bring the places that call it. A name of several places brings the whole functions where these are short, else
    /// a line for each. A text brings a line for each place, then
    /// the whole functions while there is room; in a file that is no code, such as `Cargo.toml` or one of Terraform, the whole
    /// block. A repository without an index is read by git alone. Behind the code of a name stand the other lines that hold it,
    /// such as those of a manifest; those in files that the compiler read are only counted. A whole path, or one that begins with `..`, is read in the clone that
    /// holds it, here and in `--in` and `--history`; paths of several clones in one call are refused.
    #[arg(required_unless_present = "history", value_name = "NAME")]
    names: Vec<String>,
    /// Tell which commits changed this, the newest first: each with its date, its message without its sign-offs, and the lines
    /// that it changed there. It is a name, a file, lines of one, a folder or a text, as `NAME` is, also a path that is gone. It
    /// may stand several times, beside names or alone, and `--in`, `--at` and `--text` hold for it too.
    #[arg(long, value_name = "what")]
    history: Vec<String>,
    /// Pass over so many of the newest commits of a history: the line behind a long one names it.
    #[arg(
        long,
        default_value_t = 0,
        requires = "history",
        value_name = "commits"
    )]
    skip: usize,
    /// Look for the names and texts there alone: in a file, by its path or the end of that, in a folder, or in what a pattern
    /// such as `crates/*/src` matches. It may stand several times. One such as `:!docs` leaves out what git leaves out by it.
    /// A file or lines of one are read wherever they lie.
    #[arg(long = "in", value_name = "path")]
    places: Vec<String>,
    /// Look for each as a text, also where it is a name: every line that holds it, and not its callers.
    #[arg(long)]
    text: bool,
    /// Up to which step up the call stack callers stand whole: 0 for none, 1 for the direct ones, and so on, or `all`. A line
    /// tells where each one of the next step calls. Default: 0, and with `--around` what the settings say of a review.
    #[arg(long, value_name = "steps")]
    callers: Option<WholeSteps>,
    /// Print too what stands around the code: the types that it names, its tests, what it calls, and who calls its callers.
    #[arg(long)]
    around: bool,
    /// Read the code of this commit, branch or tag of the clone, and not the folder. As `<owner>/<name>@<commit>`, or with a
    /// branch or a tag behind the `@`, it is read in any folder: from the daemon's copy of that repository, and what that lacks
    /// is fetched.
    #[arg(long, value_name = "commit")]
    at: Option<At>,
    /// Print too what stands in this conversation already, from a review or an earlier `co code`: for a subagent, which has
    /// not read it, and for an output that goes into a pipe or a file.
    #[arg(long)]
    whole: bool,
}

impl CodeArgs {
    /// The clone that its paths lead to from the folder `from`, where that is another one than holds `from`: each that climbs out
    /// of `from` stands whole then. Refused where they lead into several.
    fn leads_to(&mut self, from: &Path) -> Result<Option<PathBuf>, Refusal> {
        let own = GitDir::of(from).map(|git| git.checkout().to_owned());
        let (names, history) = match self.text {
            true => (&mut [][..], &mut [][..]),
            false => (&mut self.names[..], &mut self.history[..]),
        };
        let words = names.iter_mut().chain(history).map(|word| (word, false));
        let places = self.places.iter_mut().map(|place| (place, true));
        let mut clones: BTreeMap<PathBuf, String> = BTreeMap::new();
        for (word, is_place) in words.chain(places) {
            let lines = word.rsplit_once(':');
            let lines = lines.filter(|(_, lines)| Asked::of(lines).is_some());
            let path = Path::new(lines.map_or(&**word, |(path, _)| path));
            let Some(whole) = path.whole(from) else {
                let here = from.join(path);
                // A name of one part may be that of a function, and is a path where it names a file.
                let is_path = is_place
                    || word.ends_with('/')
                    || path.components().nth(1).is_some()
                    || here.is_file();
                if let Some(own) = own.as_ref().filter(|_| is_path && here.exists()) {
                    clones.entry(own.clone()).or_insert_with(|| word.clone());
                }
                continue;
            };
            // One that is gone lies in the clone of the folder that is left.
            let there = whole.ancestors().find(|path| path.exists());
            let Some(git) = there.and_then(GitDir::of) else {
                continue;
            };
            // A link of the clone here is a file of it, wherever it leads, and a clone within its folder is one of its own.
            let is_here = |own: &&PathBuf| {
                whole.below(own).is_some()
                    && (git.checkout() == *own || !git.checkout().starts_with(own))
            };
            if let Some(own) = own.as_ref().filter(is_here) {
                clones.entry(own.clone()).or_insert_with(|| word.clone());
                continue;
            }
            let whole = match lines {
                Some((_, lines)) => format!("{}:{lines}", whole.display()),
                None => whole.display().to_string(),
            };
            clones
                .entry(git.checkout().to_owned())
                .or_insert_with(|| word.clone());
            // What stands behind it says that a folder is meant.
            if !path.is_absolute() {
                let end = if word.ends_with('/') { "/" } else { "" };
                *word = whole + end;
            }
        }
        if clones.len() > 1 {
            let all = clones
                .iter()
                .map(|(clone, word)| format!("`{word}` in {}", clone.display()));
            return Err(Refusal::new(format!(
                "co code: one call reads one clone, and these paths lie in several: {}. Ask for those of each in a call of its own",
                all.collect::<Vec<_>>().join(", ")
            )));
        }
        let clone = clones.into_keys().next();
        Ok(clone.filter(|clone| own.as_ref() != Some(clone)))
    }
}

/// The commit whose code somebody asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum At {
    /// One that the clone here knows by this name.
    Here(String),
    /// One of this repository, by its full id.
    Of(Repo, Sha),
    /// One of this repository, by the beginning of its id.
    Begins(Repo, String),
    /// The newest one of this branch or tag of this repository.
    Newest(Repo, String),
}

impl At {
    /// Whether `commit` may be the beginning of a commit's id.
    fn is_short(commit: &str) -> bool {
        (4..40).contains(&commit.len())
            && commit.bytes().all(|sign| sign.is_ascii_hexdigit())
    }

    /// Whether `name` may be that of a branch or a tag: git writes the steps from one in signs that none has.
    fn is_branch(name: &str) -> bool {
        let is_sign = |sign: char| sign.is_ascii_alphanumeric() || "-_./+".contains(sign);
        !name.is_empty() && !name.contains("..") && name.chars().all(is_sign)
    }
}

impl FromStr for At {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<At, Infallible> {
        let named = text
            .split_once('@')
            .and_then(|(repo, commit)| Some((repo.parse().ok()?, commit)));
        let Some((repo, commit)) = named else {
            return Ok(At::Here(text.to_owned()));
        };
        Ok(match commit.parse() {
            Ok(commit) => At::Of(repo, commit),
            Err(_) if At::is_short(commit) => At::Begins(repo, commit.to_owned()),
            Err(_) if At::is_branch(commit) => At::Newest(repo, commit.to_owned()),
            Err(_) => At::Here(text.to_owned()),
        })
    }
}

/// What stands in the conversation that asks.
pub(crate) struct Reader {
    /// The folder of its looks.
    looks: PathBuf,
    seen: Seen,
    /// Where an answer waits for the hook behind its call.
    answers: Answers,
}

/// A look that a conversation had.
enum Had {
    Code(CodeLook),
    Request(Look),
}

impl Reader {
    /// None outside of a conversation.
    fn of(company: &Company<'_>) -> Result<Option<Reader>, Refusal> {
        let session = Session::from_env(company.env(), None).ok();
        let conversation = session.and_then(|session| session.claude);
        let conversation: Option<Conversation> =
            conversation.and_then(|id| id.parse().ok());
        let Some(conversation) = conversation else {
            return Ok(None);
        };
        let home = company.home()?;
        Ok(Some(Reader {
            looks: home.cache(LOOKS).join(conversation.as_str()),
            seen: Seen::of(home, &conversation),
            answers: Answers::of(home, &conversation),
        }))
    }

    /// What it has of `files` of `repo`: the repository `lent` holds the commits of the reviews.
    fn above<'g>(
        &self,
        (repo, files): (&Repo, &BTreeSet<&str>),
        lent: impl FnOnce() -> Result<LentRepo<'g>, LentError>,
    ) -> Result<CodeAbove, Refusal> {
        let mut looks = Vec::new();
        let listed = fs::read_dir(&self.looks).if_there().map_err(Refusal::of)?;
        for entry in listed.into_iter().flatten() {
            let path = entry.map_err(Refusal::of)?.path();
            let since = path.metadata().and_then(|of| of.modified());
            // A call beside this one writes its look under another name first.
            let Some(since) = since.if_there().map_err(Refusal::of)? else {
                continue;
            };
            if path.extension().is_some_and(|end| end == CodeLook::FILE) {
                match CodeLook::read(&path) {
                    Ok(look) if look.repo != *repo => {}
                    Ok(look) => {
                        let parts = vec![BTreeSet::from([look.mark.clone()])];
                        looks.push((parts, (since, Had::Code(look))));
                    }
                    Err(error) => {
                        tracing::warn!(path = %path.display(), %error, "an earlier look at code does not read");
                    }
                }
            } else if let Some(Kept { looks: kept }) = Kept::read(&path) {
                for look in kept.into_iter().rev() {
                    looks.push((look.parts.clone(), (since, Had::Request(look))));
                }
            }
        }
        let mut looks = self.seen.in_sight(looks).map_err(Refusal::of)?;
        looks.sort_by_key(|(since, _)| Reverse(*since));
        let commits: Vec<(&Sha, &str)> = looks
            .iter()
            .filter_map(|(_, look)| match look {
                Had::Request(look) => Some(look),
                Had::Code(_) => None,
            })
            .flat_map(|look| look.files().map(|file| (&look.head, file)))
            .filter(|(_, file)| files.contains(file))
            .collect();
        let texts = match commits.is_empty() {
            true => Vec::new(),
            false => lent()
                .and_then(|lent| lent.texts(&commits))
                .map_err(Refusal::of)?,
        };
        let mut texts = commits
            .into_iter()
            .zip(texts)
            .collect::<Vec<_>>()
            .into_iter();
        let mut read: Vec<(usize, String, String)> = Vec::new();
        for (nth, (_, look)) in looks.iter().enumerate() {
            let Had::Request(look) = look else { continue };
            let count = look.files().filter(|file| files.contains(file)).count();
            for ((_, file), text) in texts.by_ref().take(count) {
                read.extend(text.map(|text| (nth, file.to_owned(), text)));
            }
        }
        let mut read = read.into_iter().peekable();
        let mut above = CodeAbove::default();
        for (nth, (_, look)) in looks.into_iter().enumerate() {
            match look {
                Had::Code(look) => above.add_code(look),
                Had::Request(look) => {
                    while let Some((_, file, text)) = read.next_if(|(of, ..)| *of == nth)
                    {
                        above.add_file(&look, &file, text);
                    }
                }
            }
        }
        Ok(above)
    }
}

/// The indexes of the repository of a clone.
pub(crate) struct Shelves<'h> {
    here: &'h Here,
    /// The repository that holds the commits which are asked for.
    folder: &'h Path,
    daemon: Shelf,
    /// Those that builds made which somebody asked for.
    asked_for: Vec<Shelf>,
}

impl<'h> Shelves<'h> {
    /// Those of `here` in the daemon's folder `state`, beside the session's `own`.
    pub(crate) fn of(here: &'h Here, state: &Path, own: Option<Shelf>) -> Shelves<'h> {
        let daemon = Shelf::of(state, &here.repo);
        let mut asked_for = vec![daemon.pointed()];
        asked_for.extend(own);
        Shelves {
            here,
            folder: &here.clone,
            daemon,
            asked_for,
        }
    }

    /// The same for commits that the repository in `folder` holds beside those of the clone.
    fn read_in(self, folder: &'h Path) -> Shelves<'h> {
        Shelves { folder, ..self }
    }

    /// That of the clone's last commit, else of the nearest one before; none where none is there.
    fn last(&self) -> Result<Option<Index>, Refusal> {
        let head = Indexed::last(self.here)?;
        Ok(head.map(|head| self.nearest(&head)).transpose()?.flatten())
    }

    /// Whether `co code` can read the commit `head`, by an index at or before it or the clone's last commit.
    pub(crate) fn can_read(&self, head: &Sha) -> Result<bool, Refusal> {
        let runner = SteadyGit::default();
        let has = |commit: &Sha| self.daemon.has_nearest(self.folder, commit, &runner);
        // One that the copy lacks is fetched as it is read, and the index of the last commit is laid on it.
        if Checkout::at(self.folder).holds_all(&[head]) && has(head)? {
            return Ok(true);
        }
        let last = Indexed::last(self.here)?;
        Ok(last.map(|last| has(&last)).transpose()?.unwrap_or_default())
    }

    /// The index of the commit `head`, else of the nearest one before. Its own tells it best: the daemon's, or one that somebody asked for.
    fn nearest(&self, head: &Sha) -> Result<Option<Index>, Refusal> {
        let (folder, runner) = (self.folder, SteadyGit::default());
        let mut found = None;
        for shelf in [&self.daemon].into_iter().chain(&self.asked_for) {
            if found.is_none() && shelf.holds(head)? {
                found = shelf.nearest_index(folder, head, &runner)?;
            }
        }
        if found.as_ref().is_none_or(|index| index.commit() != head) {
            let nearest = self.daemon.nearest_index(folder, head, &runner)?;
            found = nearest.or(found);
        }
        Ok(found)
    }
}

/// Why the code of a folder is not read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unread {
    /// The folder is in no clone.
    #[error(
        "co code: {} is in no clone of a repository: run it in one, or name the commit as `--at <owner>/<name>@<commit or branch>`, \
         which is read in any folder",
        .0.display()
    )]
    NoClone(PathBuf),
    /// The clone lacks the commit that is asked for.
    #[error("co code: {} has no commit `{at}`: `git fetch origin` brings what was pushed", .clone.display())]
    NoCommit { clone: PathBuf, at: String },
    /// Several commits begin so.
    #[error("co code: {} commits begin with `{at}`; name one by more of its id: {}", .commits.len(), Shas(.commits))]
    Several { at: String, commits: Vec<Sha> },
    /// The look itself broke.
    #[error(transparent)]
    Broke(#[from] Refusal),
}

impl Refuses for Unread {}

/// Commits, as a sentence lists them.
struct Shas<'s>(&'s [Sha]);

impl fmt::Display for Shas<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let all: Vec<&str> = self.0.iter().map(Sha::as_str).collect();
        f.write_str(&all.join(", "))
    }
}

/// The code of a clone with the index that tells who calls whom in it.
pub(crate) struct Indexed {
    folder: PathBuf,
    /// The clone or the daemon's copy that stays when this has gone.
    clone: PathBuf,
    repo: Repo,
    /// The daemon's copy of its repository, which holds the commits of reviews; none where it keeps none.
    copy: Option<PathBuf>,
    index: Index,
    /// Whether no commit has an index that tells of this one, so that git alone does.
    is_blank: bool,
    /// The commit that is asked for, or the last one of the folder.
    head: Sha,
    /// What is read.
    tree: Tree,
    /// Whether the reader named the repository, and so may stand in no clone of it.
    is_named: bool,
    /// Whether it is another clone than the one where the command is typed.
    is_elsewhere: bool,
    /// The files that differ from the index's commit.
    differ: Vec<String>,
    /// Holds what was fetched for it, for as long as it is read.
    _at_hand: Option<AtHand>,
}

impl Indexed {
    /// That of the clone that holds `folder`, or of the commit `at` there or in the daemon's copy that the folder is; none where
    /// the clone has no commit yet.
    pub(crate) fn at(
        folder: &Path,
        at: Option<&str>,
        company: &Company<'_>,
        own: impl FnOnce(&Here) -> Option<Shelf>,
    ) -> Result<Option<Indexed>, Unread> {
        // A copy has no files of its own, so it is read at a commit alone.
        let copy = match at {
            Some(_) => StateCopies::of(company.state_dir()?).read_at(folder),
            None => None,
        };
        let is_named = copy.is_some();
        if !is_named && GitDir::of(folder).is_none() {
            return Err(Unread::NoClone(folder.to_owned()));
        }
        let here = match copy {
            Some(repo) => Here {
                clone: folder.to_owned(),
                repo,
            },
            None => Here::of(folder, &company.records_home()?)?,
        };
        let head = Indexed::commit(&here, at.unwrap_or("HEAD"))?;
        if let (Some(at), None) = (at, &head) {
            let commits = Indexed::beginning(&here, at)?;
            let at = at.to_owned();
            return Err(match commits.is_empty() {
                true => Unread::NoCommit {
                    clone: here.clone,
                    at,
                },
                false => Unread::Several { at, commits },
            });
        }
        let Some(head) = head else {
            return Ok(None);
        };
        let tree = match at {
            Some(_) => Tree::Commit(head.clone()),
            None => Tree::Folder,
        };
        let indexed = Indexed::read((&here, None), (head, tree), company, own)?;
        Ok(Some(Indexed {
            is_named,
            ..indexed
        }))
    }

    /// That of the commit `asked` for, in the clone that holds `folder` or of a named repository.
    pub(crate) fn asked(
        asked: &At,
        folder: &Path,
        company: &Company<'_>,
        own: impl FnOnce(&Here) -> Option<Shelf>,
    ) -> Result<Indexed, Refusal> {
        let (repo, commit) = match asked {
            At::Here(name) => {
                let indexed = Indexed::at(folder, Some(name), company, own)?;
                return indexed.ok_or_else(Indexed::no_commit);
            }
            At::Of(repo, commit) => (repo, commit.clone()),
            At::Begins(repo, short) => {
                (repo, Indexed::whole_id((repo, short), folder, company)?)
            }
            At::Newest(repo, name) => (repo, Indexed::newest((repo, name), company)?),
        };
        Indexed::named((repo, &commit), folder, company, own)
    }

    /// Why a clone that is new has no code of a commit.
    pub(crate) fn no_commit() -> Refusal {
        Refusal::new("co code: this clone has no commit yet")
    }

    /// The commit that is asked for, or the last one of the folder that it is.
    pub(crate) fn head(&self) -> &Sha {
        &self.head
    }

    /// The repository.
    pub(crate) fn repo(&self) -> &Repo {
        &self.repo
    }

    /// The folder whose repository holds its commits.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// The commit that is read; none where that is the folder as it stands.
    pub(crate) fn commit_read(&self) -> Option<&Sha> {
        match &self.tree {
            Tree::Commit(at) => Some(at),
            Tree::Folder => None,
        }
    }

    /// The text of each of `files` that is there.
    pub(crate) fn texts(
        &self,
        files: BTreeSet<&str>,
    ) -> Result<BTreeMap<String, String>, Refusal> {
        self.source(&SteadyGit::default())?.texts(files)
    }

    /// That of `commit` of `repo`, from the daemon's copy or the clone of it that holds `folder`, whichever has it. Where both lack
    /// it, it is fetched beside the first of them.
    fn named(
        (repo, commit): (&Repo, &Sha),
        folder: &Path,
        company: &Company<'_>,
        own: impl FnOnce(&Here) -> Option<Shelf>,
    ) -> Result<Indexed, Refusal> {
        let all = Indexed::clones(repo, folder, company)?;
        let holds = |here: &&Here| Checkout::at(&here.clone).holds_all(&[commit]);
        let Some(here) = all.iter().find(holds).or(all.first()) else {
            return Err(Indexed::no_copy(repo));
        };
        let login = company.build().fetches_as();
        let source = Fetches::github(login).with_places(places(), company.home()?);
        let at_hand =
            AtHand::of_copy(Checkout::at(&here.clone), &source, repo, &[commit])
                .map_err(|error| {
                    tracing::warn!(%repo, %error, "co code: what the copy lacks was not fetched");
                    Refusal::new(format!(
                        "co code: the daemon's copy of {repo} lacks {commit}, and it was not fetched: ask again, or run `git \
                         fetch origin pull/<number>/head` in a clone of it and there `co code --at {commit}`"
                    ))
                })?;
        let read = (commit.clone(), Tree::Commit(commit.clone()));
        let indexed = Indexed::read((here, Some(at_hand)), read, company, own)?;
        Ok(Indexed {
            is_named: true,
            ..indexed
        })
    }

    /// The daemon's copy of `repo` and the clone of it that holds `folder`, as far as they are there.
    fn clones(
        repo: &Repo,
        folder: &Path,
        company: &Company<'_>,
    ) -> Result<Vec<Here>, Refusal> {
        let copy = StateCopies::of(company.state_dir()?).read_by(repo);
        let copy = copy.map(|clone| Here {
            clone,
            repo: repo.clone(),
        });
        let clone = Here::of(folder, &company.records_home()?).ok();
        let clone = clone.filter(|here| here.repo == *repo);
        Ok([copy, clone].into_iter().flatten().collect())
    }

    fn no_copy(repo: &Repo) -> Refusal {
        Refusal::new(format!(
            "co code: the daemon has no copy of {repo}, since no open task works there: run it in a clone of that"
        ))
    }

    /// The one commit of `repo` whose id begins with `short`, in the daemon's copy or in the clone of it that holds `folder`; where
    /// neither has one, GitHub names it.
    fn whole_id(
        (repo, short): (&Repo, &str),
        folder: &Path,
        company: &Company<'_>,
    ) -> Result<Sha, Unread> {
        let all = Indexed::clones(repo, folder, company)?;
        let mut commits = BTreeSet::new();
        for here in &all {
            commits.extend(Indexed::beginning(here, short)?);
        }
        let mut commits: Vec<Sha> = commits.into_iter().collect();
        match (commits.pop(), &commits[..]) {
            (Some(commit), []) => Ok(commit),
            (Some(last), _) => {
                commits.push(last);
                Err(Unread::Several {
                    at: short.to_owned(),
                    commits,
                })
            }
            (None, _) if all.is_empty() => Err(Indexed::no_copy(repo).into()),
            (None, _) => Ok(Indexed::told_by_github((repo, short), company)?),
        }
    }

    /// The commit of `repo` whose id begins with `short`, as GitHub names it.
    fn told_by_github(
        (repo, short): (&Repo, &str),
        company: &Company<'_>,
    ) -> Result<Sha, Refusal> {
        // A commit shares itself with itself, and GitHub writes that by its full id.
        let named = company.github().and_then(|github| {
            let named = github.merge_base(repo, short, short);
            named.map_err(Refusal::of)
        });
        let why = match named {
            // A branch may have such a name too.
            Ok(commit) if commit.as_str().starts_with(&short.to_ascii_lowercase()) => {
                return Ok(commit);
            }
            Ok(other) => format!("it means {other} by that"),
            Err(error) => error.to_string(),
        };
        Err(Refusal::new(format!(
            "co code: no commit of {repo} here begins with `{short}`, and GitHub names none: {why}"
        )))
    }

    /// The newest commit of the branch or tag `name` of `repo`, or of its default branch by [`CodeAt::NEWEST`]: of a branch of a
    /// repository that stands on this computer, as its checkout has it, else as GitHub has it now. The daemon's copy may be behind.
    fn newest(
        (repo, name): (&Repo, &str),
        company: &Company<'_>,
    ) -> Result<Sha, Refusal> {
        if let Some(place) = places().iter().find(|place| place.repo == *repo) {
            let branch = match name {
                CodeAt::NEWEST => place.main_ref(),
                _ => format!("refs/heads/{name}"),
            };
            let checkout = GitDir::of(&place.folder(&company.records_home()?));
            if let Some(newest) = checkout.and_then(|git| git.commit(&branch)) {
                return Ok(newest);
            }
        }
        // A branch shares its newest commit with itself.
        let named = company.github()?.merge_base(repo, name, name);
        named.map_err(|error| {
            Refusal::new(format!(
                "co code: GitHub names no branch or tag `{name}` of {repo}: {error}"
            ))
        })
    }

    /// The commits in `here` whose ids begin with `short`; none for another word.
    fn beginning(here: &Here, short: &str) -> Result<Vec<Sha>, Refusal> {
        if !At::is_short(short) {
            return Ok(Vec::new());
        }
        let named = format!("--disambiguate={short}");
        let told = here.ran(&["rev-parse", &named]).and_then(Done::checked);
        let told = told.map_err(Refusal::of)?.stdout;
        let told = String::from_utf8_lossy(&told);
        let ids: Vec<&str> = told.lines().collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        // Files and folders have such ids too, and git lists the commits alone.
        let listed = here.ran(&[&["rev-list", "--no-walk"], &ids[..]].concat());
        let listed = listed.and_then(Done::checked).map_err(Refusal::of)?.stdout;
        let commits = String::from_utf8_lossy(&listed);
        commits
            .lines()
            .map(|commit| commit.parse().map_err(Refusal::of))
            .collect()
    }

    /// The commit that `name` stands for in `here`; none where there is none.
    fn commit(here: &Here, name: &str) -> Result<Option<Sha>, Refusal> {
        let named = format!("{name}^{{commit}}");
        here.commit(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &named,
        ])
    }

    /// The last commit of `here`: that of its folder, and in a copy, which has none, the newest one of its branches.
    fn last(here: &Here) -> Result<Option<Sha>, Refusal> {
        if let Some(own) = Indexed::commit(here, "HEAD")? {
            return Ok(Some(own));
        }
        let newest = [
            "for-each-ref",
            "--count=1",
            "--sort=-committerdate",
            "--format=%(objectname)",
            "refs/heads",
        ];
        let told = here.ran(&newest).and_then(Done::checked);
        let told = told.map_err(Refusal::of)?.stdout;
        Ok(String::from_utf8_lossy(&told).trim().parse().ok())
    }

    /// The code of `tree` in `here`, whose commit is `head`, or in the repository `at_hand` that has it beside that. Where no
    /// commit at or before that, or the last one of `here`, has an index, nothing is known of what stands there.
    fn read(
        (here, at_hand): (&Here, Option<AtHand>),
        (head, tree): (Sha, Tree),
        company: &Company<'_>,
        own: impl FnOnce(&Here) -> Option<Shelf>,
    ) -> Result<Indexed, Refusal> {
        let folder = match &at_hand {
            Some(at_hand) => at_hand.checkout().path().to_owned(),
            None => here.clone.clone(),
        };
        let shelves =
            Shelves::of(here, &company.state_dir()?, own(here)).read_in(&folder);
        let mut found = shelves.nearest(&head)?;
        // Few are kept: that of the last commit is laid on an older one as well.
        if tree != Tree::Folder && found.is_none() {
            found = shelves.last()?;
        }
        let copy = StateCopies::of(company.state_dir()?).read_by(&here.repo);
        let Some(index) = found else {
            return Ok(Indexed {
                folder,
                clone: here.clone.clone(),
                repo: here.repo.clone(),
                copy,
                index: Index::blank(head.clone()),
                is_blank: true,
                head,
                tree,
                is_named: false,
                is_elsewhere: false,
                differ: Vec::new(),
                _at_hand: at_hand,
            });
        };
        // Whatever folder it is asked in, git follows none of the settings there.
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(&folder).map_err(Refusal::of)?;
        let lent = lent
            .over(&folder)
            .at_most("the lines that changed in this folder", MOST_TEXT);
        let to = match &tree {
            Tree::Commit(at) => Some(at),
            Tree::Folder => None,
        };
        let (index, differ) = index
            .laid_on(to, |words| lent.git(words))
            .map_err(Refusal::of)?;
        Ok(Indexed {
            folder,
            clone: here.clone.clone(),
            repo: here.repo.clone(),
            copy,
            index,
            is_blank: false,
            head,
            tree,
            is_named: false,
            is_elsewhere: false,
            differ,
            _at_hand: at_hand,
        })
    }

    /// What `word` means there, in the files `within` where these are some; its path may begin with that of the clone. A file, or
    /// a line of one, that is not `within` is meant all the same.
    pub(crate) fn meant(&self, word: &str, within: Option<&Within>) -> Meant {
        let files = within.map(|within| &within.files);
        let below = Path::new(word).below(&self.folder);
        let word = below.as_deref().unwrap_or(word);
        let meant = self.index.meant(word, files);
        // Of lines the index knows one alone: of several files with that name none is meant.
        if meant == Meant::Nothing
            && let Some((file, lines)) = word.rsplit_once(':')
            && Asked::of(lines).is_some()
            && let found @ Meant::Files(_) = self.index.meant(file, files)
        {
            return found;
        }
        if meant == Meant::Nothing && files.is_some() {
            let is_line = word.rsplit_once(':').and_then(|(_, line)| Asked::of(line));
            return match self.index.meant(word, None) {
                found @ (Meant::File(..) | Meant::Files(_)) => found,
                found if is_line.is_some() => found,
                _ => meant,
            };
        }
        meant
    }

    /// What tells the answers apart that begin the same: how many files differ says nothing new.
    fn begins_as(&self) -> String {
        let read = match &self.tree {
            Tree::Folder => "folder",
            Tree::Commit(at) => at.as_str(),
        };
        let differs = !self.differ.is_empty();
        let elsewhere = match self.is_elsewhere {
            true => self.folder.display().to_string(),
            false => String::new(),
        };
        let (repo, commit, blank) = (&self.repo, self.index.commit(), self.is_blank);
        format!("{repo} {read} {commit} {differs} {blank} {elsewhere}")
    }

    /// The first line: which commit tells the callers, and of which files it does not know the newest code.
    fn begins(&self) -> String {
        let commit = self.index.commit().short_sha();
        let place = match self.is_elsewhere {
            true => format!(" in {}", self.folder.display()),
            false => String::new(),
        };
        let read = match &self.tree {
            Tree::Folder if self.is_elsewhere => format!("as it stands{place}"),
            Tree::Folder => "as it stands in this folder".to_owned(),
            // Of a named repository the id may have been completed, and another commit was meant.
            Tree::Commit(at) if self.is_named => format!("of {at}"),
            Tree::Commit(at) => format!("of {}{place}", at.short_sha()),
        };
        if self.is_blank {
            let untracked = match &self.tree {
                Tree::Folder => " Files that git does not track are not looked at.",
                Tree::Commit(_) => "",
            };
            return format!(
                "The code {read}, by git alone: {} has no index at or before {commit}, so names and callers are not known. A \
                 name is looked for as a text.{untracked}\n",
                self.repo
            );
        }
        let mut told = match self.differ.len() {
            0 if self.is_named => format!("The code {read}, by its index.\n"),
            0 => format!("The code of {commit}{place}, by its index.\n"),
            differ => format!(
                "The code {read}. Who calls whom is read at {commit}: calls that came or went since are not known. \
                 Files that differ from that commit: {differ}.\n"
            ),
        };
        for gap in self.index.gaps() {
            writeln!(told, "- {gap}").ok();
        }
        told
    }

    /// That it holds no `word` in the files `within`, where these are some, and on so many `lines` of them the text stands that
    /// it `reads` as.
    fn lacks(
        &self,
        word: &str,
        (lines, reads): (usize, Reads<'_>),
        within: Option<&Within>,
    ) -> String {
        let index = self.index.commit().short_sha();
        let place = within.map(Within::told).unwrap_or_default();
        let elsewhere = within.map(|_| match self.meant(word, None) {
            Meant::One(_, others) => others.len() + 1,
            Meant::Several(all) => all.len(),
            Meant::Parts(all) => all.len(),
            Meant::File(..) | Meant::Files(_) | Meant::Nothing => 0,
        });
        let mut told = match elsewhere {
            _ if self.is_blank || self.meant(word, within) != Meant::Nothing => {
                format!("\n`{word}` is looked for as a text.")
            }
            Some(count) if count > 0 => format!(
                "\nNone has the name `{word}`{place}, and {count} elsewhere: `{}`.",
                self.command(&[word])
            ),
            _ => format!("\nThe index of {index} holds no `{word}`{place}."),
        };
        match reads {
            Reads::Text | Reads::Choice => {}
            Reads::Loose(is_pattern) => {
                told += " No line holds it as it is written.";
                told += match is_pattern {
                    true => {
                        " Read as `git grep -P -i` does, a pattern in large or small letters:"
                    }
                    false => " In other letters:",
                };
            }
            Reads::Sided => {
                told += " It is read sign for sign alone, since nothing stands at one side of a `|`."
            }
            Reads::NotOtherwise(why) => {
                write!(
                    told,
                    " Whether one holds it in other letters is not known: {why}."
                )
                .ok();
            }
            Reads::NoPattern(why) => {
                write!(
                    told,
                    " It is read sign for sign, in other letters too, since git does not read it as a pattern: {why}."
                )
                .ok();
            }
            Reads::Unread(why) => {
                write!(
                    told,
                    " It is read sign for sign alone, since git reads no choice in it: {why}. `\\(` is a bracket of the text."
                )
                .ok();
            }
        }
        let is_choice = matches!(reads, Reads::Choice);
        told += &match (lines, is_choice) {
            (0, true) => {
                format!(" No line{place} holds one of the texts of that choice.")
            }
            (0, false) => format!(" No line{place} holds that text sign for sign."),
            (1, true) => {
                format!(" One line{place} holds one of the texts of that choice:")
            }
            (lines, true) => {
                format!(" {lines} lines{place} hold one of the texts of that choice:")
            }
            (1, false) => format!(" One line{place} holds that text:"),
            (lines, false) => format!(" {lines} lines{place} hold that text:"),
        };
        if lines == 0 {
            if matches!(reads, Reads::Text) {
                told += " Nor does one hold it in other letters, or as a pattern where it has the signs of one. `one|other` is a \
                         choice of two.";
            }
            if !self.is_blank {
                told +=
                    " A file that git does not track is searched only where it is code.";
            }
        }
        told + "\n"
    }

    /// How the command begins that is typed where this one is.
    fn program(&self) -> String {
        match self.is_elsewhere {
            true => format!("cd {} && co code", quoted(&self.folder.to_string_lossy())),
            false => "co code".to_owned(),
        }
    }

    /// The command that prints what `words` ask for there.
    fn command(&self, words: &[&str]) -> String {
        let mut command = self.program();
        if let Tree::Commit(at) = &self.tree {
            match self.is_named {
                true => write!(command, " --at {}@{at}", self.repo).ok(),
                false => write!(command, " --at {}", at.short_sha()).ok(),
            };
        }
        for word in words {
            write!(command, " {}", quoted(word)).ok();
        }
        command
    }

    /// The command that looks for `word` as a text in `places`.
    fn searches(&self, source: &Source<'_>, word: &str, places: &[&str]) -> String {
        let mut words = Vec::new();
        let is_told = self.meant(word, None) != Meant::Nothing
            || self.nearest(word, None).is_some()
            || self.each_named(word, None).is_some();
        if is_told || source.has_folder(word) {
            words.push("--text");
        }
        words.extend(places.iter().flat_map(|place| ["--in", place]));
        words.extend(["--", word]);
        self.command(&words)
    }

    /// What stands before an outline, with the command that prints the file's text: where not all of its items have a line, the
    /// one too that prints what stands behind the `first` ones.
    fn heads(&self, Outline { file, holds, lines }: &Outline, first: usize) -> String {
        let below = holds.get(first).zip(holds.last()).map(|(next, last)| {
            let lines = next.at.line..last.at.line + 1;
            let command = self.command(&[&Asked::written(file, &lines)]);
            format!(", the first {first} here, and `{command}` prints the others")
        });
        let below = below.unwrap_or_default();
        let text = lines.as_ref().map(|lines| {
            let command = self.command(&[&Asked::written(file, lines)]);
            format!("; `{command}` prints its text")
        });
        let text = text.unwrap_or_default();
        format!("\n{file} holds {}{below}{text}:\n", holds.len())
    }

    /// `item` with what stands `around` it.
    fn wanted(&self, item: &Listed, around: Around) -> Wanted {
        // By a line of it alone a long constant comes in part.
        let own = around.reaches.changed.first();
        let place = match own.filter(|_| item.what == What::Value) {
            Some(_) if !around.is_alone && self.is_alone_named(item) => item.name.clone(),
            Some(own) => lines_at(&item.at.file, &own.body),
            None => format!("{}:{}", item.at.file, item.at.line),
        };
        Wanted {
            head: format!("\n## `{}`, {}\n", item.name, item.what),
            around,
            command: self.command(&[]),
            place: quoted(&place),
            uncut: Vec::new(),
        }
    }

    /// What stands nearest to the path `word`, which names nothing `within`; none where it names something elsewhere.
    fn nearest(&self, word: &str, within: Option<&Within>) -> Option<Nearest> {
        if within.is_some() && self.meant(word, None).is_item() {
            return None;
        }
        self.index.nearest(word, within.map(|one| &one.files))
    }

    /// Those of the types `owner` whose own code names `part`, where the index does not tell their variants and fields; none where
    /// none does.
    fn with_part(
        &self,
        source: &mut Source<'_>,
        owner: &Meant,
        part: &str,
    ) -> Result<Option<Meant>, Refusal> {
        let all = match owner {
            Meant::One(one, others) => [std::slice::from_ref(one), others].concat(),
            Meant::Several(all) => all.clone(),
            _ => return Ok(None),
        };
        let untold = |item: &Listed| !self.tells_parts(item);
        let all: Vec<Listed> = all.into_iter().filter(untold).collect();
        let texts = source.texts(all.iter().map(|item| &*item.at.file).collect())?;
        let is_end = |sign: char| !(sign.is_alphanumeric() || sign == '_');
        let names = |line: &str| {
            !line.trim_start().starts_with("//")
                && line.split(is_end).any(|word| word == part)
        };
        let has_part = |item: &Listed| {
            let text = texts.get(&item.at.file).map_or("", String::as_str);
            self.index.alone(item).reaches.changed.iter().any(|own| {
                let lines = text.lines().skip(own.body.start.saturating_sub(1) as usize);
                lines.take(own.body.len()).any(names)
            })
        };
        let mut with: Vec<Listed> = all.into_iter().filter(has_part).collect();
        Ok(match with.len() {
            0 => None,
            1 => Some(Meant::One(with.remove(0), Vec::new())),
            _ => Some(Meant::Several(with)),
        })
    }

    /// Whether the index tells each variant and field of `item` as the code stands here.
    fn tells_parts(&self, item: &Listed) -> bool {
        self.index.tells_parts(item) && !self.differ.contains(&item.at.file)
    }

    /// The type `of` with who names its `part`.
    fn part(&self, of: &Listed, part: &TypePart) -> Wanted {
        Wanted {
            head: format!("\n## `{}::{}`, {}\n", of.name, part.name, part.kind),
            ..self.wanted(of, self.index.around_part(of, part))
        }
    }

    /// Each side of the choice `word` with what it means, where the index answers all of them; none for any other.
    fn each_named<'w>(
        &self,
        word: &'w str,
        within: Option<&Within>,
    ) -> Option<Vec<(&'w str, Meant)>> {
        let sides = Choice::sides(word)?.into_iter();
        let sides = sides.map(|side| {
            let meant = self.meant(side.trim(), within);
            let is_told = meant.is_item()
                || (meant == Meant::Nothing
                    && self.nearest(side.trim(), within).is_some());
            is_told.then_some((side.trim(), meant))
        });
        sides.collect()
    }

    /// Whether the name of `item` means it and nothing else.
    fn is_alone_named(&self, item: &Listed) -> bool {
        matches!(self.meant(&item.name, None), Meant::One(one, others) if one == *item && others.is_empty())
    }

    /// Whole what stands on the `lines` of `file`, with nothing around it, by its first line. Of a line in no item the block
    /// stands that it opens, else all between the item before and the one behind, so that a function newer than the index is
    /// whole.
    fn on(
        &self,
        source: &mut Source<'_>,
        (file, lines): (&str, &BTreeSet<u32>),
    ) -> Result<Vec<Wanted>, Refusal> {
        let Some(whole) = source.text(file)? else {
            return Ok(Vec::new());
        };
        let text: Vec<&str> = whole.lines().collect();
        let text = Text(&text);
        let there = lines.iter().copied().filter(|line| text.has(*line));
        let Standing { items, loose, bare } = self.standing((file, &whole), there);
        let mut found: Vec<(u32, Wanted)> = Vec::new();
        for item in &items {
            let around = self.index.alone(item);
            let own = around.reaches.changed.first();
            let start = own.map_or(0, |own| own.body.start);
            found.push((start, self.wanted(item, around)));
        }
        let blocks = LazyCell::new(|| Blocks::of(file, &whole));
        // Behind each part all of what it is one of, and the line in it that opens what nothing closes.
        type Lacks = (Option<Range<u32>>, Option<u32>);
        let mut plain: BTreeMap<(u32, u32), Lacks> = loose
            .into_iter()
            .map(|part| (part, Lacks::default()))
            .collect();
        for line in bare {
            // What was found for a line before it may hold it: its text is read once for all of these.
            let mut before = plain.range(..=(line, u32::MAX));
            if before.next_back().is_some_and(|((_, to), _)| line < *to) {
                continue;
            }
            // A line such as `impl Kept {` is in no item, and what it opens holds some.
            let known = self.index.between(file, line).and_then(|between| {
                let opens = blocks.opens(line);
                let opens =
                    opens.map(|one| ((one.lines.start, one.lines.end), one.unclosed));
                let around =
                    opens.or_else(|| text.trimmed(between).map(|part| (part, None)));
                around.filter(|((from, to), _)| text.size(&(*from..*to)) <= NEW)
            });
            let (part, lacks) = match known {
                Some((part, unclosed)) => (part, (None, unclosed)),
                None => match blocks.around(line) {
                    Some(Block {
                        lines,
                        of,
                        unclosed,
                    }) => ((lines.start, lines.end), (of, unclosed)),
                    None => ((line, line + 1), Lacks::default()),
                },
            };
            plain.insert(part, lacks);
        }
        // The lines near two places of a long block may be the same.
        let mut parts: Vec<(Range<u32>, Lacks)> = Vec::new();
        for ((from, to), (of, unclosed)) in plain {
            match parts.last_mut() {
                Some((last, lacks)) if from < last.end => {
                    last.end = last.end.max(to);
                    lacks.0 = lacks.0.take().or(of);
                    lacks.1 = lacks.1.or(unclosed);
                }
                _ => parts.push((from..to, (of, unclosed))),
            }
        }
        for (lines, (of, unclosed)) in parts {
            let from = lines.start;
            let mut wanted = self.lines(file, lines.clone());
            if let Some(of) = of.filter(|of| *of != lines) {
                let command = self.command(&[&Asked::written(file, &of)]);
                let head = blocks.head(&of).unwrap_or(file);
                writeln!(
                    wanted.head,
                    "A part of the {} lines of `{}`: `{command}` prints all.",
                    of.len(),
                    head.trim().within_line()
                )
                .ok();
            }
            if let Some(line) = unclosed {
                writeln!(
                    wanted.head,
                    "It may be cut: nothing closes what line {line} opens."
                )
                .ok();
            }
            found.push((from, wanted));
        }
        found.sort_by_key(|(from, _)| *from);
        Ok(found.into_iter().map(|(_, wanted)| wanted).collect())
    }

    /// What holds the `lines` of `file`, whose text is `text`. Of a script the lines in no function and no type have their statements,
    /// and of a constant that is long those stand which are near.
    fn standing(
        &self,
        (file, text): (&str, &str),
        lines: impl IntoIterator<Item = u32>,
    ) -> Standing {
        let lines: Vec<u32> = lines.into_iter().collect();
        let OnLines { items, bare } = self.index.on(file, lines.iter().copied());
        let bare: Vec<u32> = bare.into_iter().flatten().collect();
        let mut standing = Standing::default();
        let mut parts: Vec<Range<u32>> = Vec::new();
        // Few files have such lines, and a script is parsed for them.
        if items.iter().all(|item| item.what != What::Value)
            && (bare.is_empty() || !is_script(file))
        {
            return Standing {
                items,
                bare,
                ..standing
            };
        }
        let outside = Outside::of(file, text);
        for item in items {
            let own = self.index.alone(&item).reaches.changed.into_iter();
            let own = own.map(|own| own.body).find(|_| item.what == What::Value);
            let near = own.map(|own| {
                let held = lines.iter().filter(|line| own.contains(line));
                let near = held.map(|line| outside.near(*line, own.clone()));
                (near.collect::<Vec<_>>(), own)
            });
            match near {
                Some((near, own)) if near.iter().any(|near| *near != own) => {
                    parts.extend(near)
                }
                _ => standing.items.push(item),
            }
        }
        for (line, around) in bare.iter().copied().zip(outside.around(&bare)) {
            match around {
                Some(around) => parts.push(around),
                None => standing.bare.push(line),
            }
        }
        parts.sort_by_key(|part| part.start);
        for part in parts {
            match standing.loose.last_mut() {
                Some((_, end)) if part.start <= *end => *end = part.end.max(*end),
                _ => standing.loose.push((part.start, part.end)),
            }
        }
        standing
    }

    /// `around` of `item`, whose code is whole also where it is a constant of a script, of which the index knows the line of its
    /// name alone. Of a long constant those lines stand that are `near` a line of it, where one is given.
    fn constant(
        &self,
        source: &mut Source<'_>,
        (item, near): (&Listed, Option<u32>),
        mut around: Around,
    ) -> Result<Around, Refusal> {
        let own = around.reaches.changed.first_mut();
        let Some(own) = own.filter(|_| item.what == What::Value) else {
            return Ok(around);
        };
        let file = &*item.at.file;
        let Some(text) = source.text(file)? else {
            return Ok(around);
        };
        let outside = Outside::of(file, &text);
        let there = match near {
            None => outside.statement(item.at.line),
            Some(line) => {
                let there = outside.around(&[line]).into_iter().flatten().next();
                there.or_else(|| Some(outside.near(line, own.body.clone())))
            }
        };
        own.body = there.unwrap_or_else(|| own.body.clone());
        Ok(around)
    }

    /// The `lines` of `file` as they stand, whatever they hold.
    fn lines(&self, file: &str, lines: Range<u32>) -> Wanted {
        let written = Asked::written(file, &lines);
        let place = lines_at(file, &lines);
        Wanted {
            head: format!("\n## {}\n", written.escape_debug()),
            command: self.command(&[]),
            place: quoted(&place),
            uncut: Vec::new(),
            around: self.index.lines_alone(file, lines),
        }
    }

    /// The `lines` of `file` as one block; none where nothing stands there. A short function at an end of them is whole.
    fn block(
        &self,
        source: &mut Source<'_>,
        (file, lines): (&str, Range<u32>),
    ) -> Result<Vec<Wanted>, Refusal> {
        let text = source.text(file)?.unwrap_or_default();
        let text: Vec<&str> = text.lines().collect();
        let text = Text(&text);
        let Some((mut from, mut to)) = text.trimmed(lines) else {
            return Ok(Vec::new());
        };
        for item in self.index.on(file, [from, to - 1]).items {
            let whole = self.index.alone(&item).reaches.changed;
            let whole = whole.into_iter().map(|own| own.body);
            for body in whole.filter(|body| text.size(body) <= NEW) {
                (from, to) = (from.min(body.start), to.max(body.end));
            }
        }
        Ok(vec![self.lines(file, from..to)])
    }

    /// What the place `word` names, a file or lines of one that the index does not tell by itself; none where it is no such.
    fn at_place(
        &self,
        source: &mut Source<'_>,
        word: &str,
    ) -> Result<Option<Vec<Wanted>>, Refusal> {
        let (path, asked) = match word.rsplit_once(':') {
            Some((path, lines)) => match Asked::of(lines) {
                Some(asked) => (path, asked),
                None => (word, Asked::File),
            },
            None => (word, Asked::File),
        };
        let Some(file) = self.file_at(source, path)? else {
            return Ok(None);
        };
        match asked {
            Asked::File => self.block(source, (&file, 1..u32::MAX)),
            Asked::Lines(lines) => self.block(source, (&file, lines)),
            Asked::Line(line) => self.on(source, (&file, &BTreeSet::from([line]))),
        }
        .map(Some)
    }

    /// The file that `path` names; none where it names none, or several.
    fn file_at(
        &self,
        source: &mut Source<'_>,
        path: &str,
    ) -> Result<Option<String>, Refusal> {
        if let Meant::File(file, _) = self.meant(path, None) {
            return Ok(Some(file));
        }
        let from = here()?;
        let below = Path::new(path).below(&self.folder);
        let (path, from) = match &below {
            Some(below) => (below.as_str(), &self.folder),
            None => (path, &from),
        };
        source.file(path, from)
    }

    /// The places of `texts` in the files `within`, a line for each, as many as `room` bytes take. A text that git does not look
    /// for says why, and the others have their places.
    fn holding(
        &self,
        source: &Source<'_>,
        texts: &[&str],
        (within, room): (Option<&Within>, usize),
    ) -> Result<(String, Places), Refusal> {
        let all = source.search(Sought::Texts(texts), within);
        let mut told = String::new();
        let mut places = Places::new();
        for word in texts {
            let alone;
            let exact = match &all {
                Ok(all) => &all.hits,
                Err(_) => match source.search(Sought::Texts(&[*word]), within) {
                    Ok(one) => {
                        alone = one;
                        &alone.hits
                    }
                    Err(error) => {
                        writeln!(told, "\nWhere `{word}` stands is not told: {error}")
                            .ok();
                        continue;
                    }
                },
            };
            let own = exact.iter().filter(|hit| hit.text.contains(word));
            let mut all: Vec<&Hit> = own.collect();
            let choice = Choice::of(word);
            // One that fails says so for its word, and the others have their answers.
            let search = |sought: Sought<'_>| {
                let lines = source.search(sought, within);
                lines.unwrap_or_else(|error| Lines {
                    unread: Some(error.to_string()),
                    ..Lines::default()
                })
            };
            let chosen = match choice {
                Some(choice) => search(Sought::Choice(choice)),
                None => Lines::default(),
            };
            // Those that hold it sign for sign stand first.
            let more = chosen.hits.iter().filter(|hit| !hit.text.contains(word));
            all.extend(more);
            let mut loose = Choice::loose(word);
            let mut others = match all.is_empty() {
                true => search(Sought::Loose(loose)),
                false => Lines::default(),
            };
            let no_pattern = others.unread.take();
            if all.is_empty() && others.hits.is_empty() && loose.is_pattern() {
                loose = Choice::text(word);
                others = search(Sought::Loose(loose));
            }
            all.extend(&others.hits);
            let read = match (choice, &chosen.unread) {
                _ if !others.hits.is_empty() => Reads::Loose(loose.is_pattern()),
                (None, _) if let Some(why) = &others.unread => Reads::NotOtherwise(why),
                (None, _) if let Some(why) = &no_pattern => Reads::NoPattern(why),
                (_, Some(why)) => Reads::Unread(why),
                (Some(_), None) => Reads::Choice,
                (None, None) if word.contains('|') => Reads::Sided,
                (None, None) => Reads::Text,
            };
            told += &self.lacks(word, (all.len(), read), within);
            told += &self.each(source, word, (&all, room / texts.len()));
            for hit in all {
                places
                    .entry(hit.file.clone())
                    .or_default()
                    .insert(hit.line, hit.text.chars().count() <= LINE);
            }
        }
        Ok((told, places))
    }

    /// The line of each of `hits` for `word`, with the item that it stands in, as many as `left` bytes take.
    fn each(
        &self,
        source: &Source<'_>,
        word: &str,
        (hits, mut left): (&[&Hit], usize),
    ) -> String {
        let mut told = String::new();
        for (nth, hit) in hits.iter().enumerate() {
            let one = self.line(hit);
            // What has no line leaves none to those behind it.
            let Some(rest) = left.checked_sub(one.len()) else {
                return told + &self.unnamed(source, word, (hits, nth));
            };
            left = rest;
            told += &one;
        }
        told
    }

    /// The line of `hit`, with the item that it stands in.
    fn line(&self, hit: &Hit) -> String {
        let text: String = hit.text.chars().take(LINE).collect();
        let holds = self.index.on(&hit.file, [hit.line]).items;
        let holds = holds.first().map(|item| format!("  (in `{}`)", item.name));
        format!(
            "{}:{}: {text}{}\n",
            hit.file.escape_debug(),
            hit.line,
            holds.unwrap_or_default()
        )
    }

    /// The lines in the files `within` that hold one of the `names` and that nothing in `found` tells at this `level`: what is said
    /// of the names without such, and a list for each other one, with the command that prints all. Of a file whose names the
    /// compiler told, they are only counted, but for a name of which not each user is told.
    fn elsewhere(
        &self,
        source: &Source<'_>,
        (names, within): (&[Letters<'_>], Option<&Within>),
        (found, level): (&Found, Level),
    ) -> Result<(String, Vec<List>), Refusal> {
        let mut told = String::new();
        let mut lists = Vec::new();
        if names.is_empty() {
            return Ok((told, lists));
        }
        let place = within.map(Within::told).unwrap_or_default();
        let places: Vec<&str> = within
            .map(|within| within.typed().collect())
            .unwrap_or_default();
        let texts: Vec<&str> = names.iter().map(|name| name.text).collect();
        let Lines { mut hits, unread } = source.search(Sought::Names(&texts), within)?;
        if let Some(why) = unread {
            writeln!(
                told,
                "\nWhich other lines hold `{}`{place} is not told: {why}",
                texts.join("`, `")
            )
            .ok();
            return Ok((told, lists));
        }
        hits.retain(|hit| !found.tells(hit, level));
        let compiled = self.index.compiled_lines();
        for Letters {
            text: name,
            lacks_users,
        } in names
        {
            let own = hits.iter().filter(|hit| hit.text.contains(name));
            let (known, mut own): (Vec<&Hit>, Vec<&Hit>) = own.partition(|hit| {
                !lacks_users
                    && compiled.holds(&hit.file, hit.line)
                    && !self.differ.contains(&hit.file)
            });
            if !known.is_empty() {
                let (lines, holds) = match known.len() {
                    1 => ("line", "holds"),
                    _ => ("lines", "hold"),
                };
                writeln!(
                    told,
                    "\nIn files that the compiler read, {} more {lines}{place} {holds} the letters `{name}`: in a comment or a text, once more \
                     in a function that stands above, or in code that was not compiled here, as that of a macro or for another system. \
                     `{}` prints all.",
                    known.len(),
                    self.searches(source, name, &places)
                )
                .ok();
            }
            if own.is_empty() {
                if known.is_empty() {
                    writeln!(told, "\nNo other line{place} holds `{name}`.").ok();
                }
                continue;
            }
            // The index knows the least of what is no code.
            own.sort_by_key(|hit| {
                (
                    !hit.is_word(name),
                    source.is_code(&hit.file),
                    hit.file.is_test(),
                )
            });
            let files: BTreeSet<&str> = own.iter().map(|hit| &*hit.file).collect();
            let title = format!("Other lines that hold `{name}`{place}");
            lists.push(List {
                head: format!(
                    "\n### {title}: {}, files with such: {}. `{}` prints all that hold it.\n",
                    own.len(),
                    files.len(),
                    self.searches(source, name, &places)
                ),
                title,
                count: own.len(),
                lines: own.iter().take(LISTED).map(|hit| self.line(hit)).collect(),
            });
        }
        Ok((told, lists))
    }

    /// How many of `hits` for `word` have no line, those from the `nth` on, and the command that goes on with them.
    fn unnamed(
        &self,
        source: &Source<'_>,
        word: &str,
        (hits, nth): (&[&Hit], usize),
    ) -> String {
        let (named, unnamed) = hits.split_at(nth);
        let Some(first) = unnamed.first() else {
            return String::new();
        };
        let is_begun = named.last().is_some_and(|last| last.file == first.file);
        let command = match is_begun {
            // By the word the same first ones would come again.
            true => {
                let same = unnamed.iter().filter(|hit| hit.file == first.file);
                let (from, to) = same
                    .fold((first.line, first.line), |(from, to), hit| {
                        (from.min(hit.line), to.max(hit.line))
                    });
                self.command(&[&Asked::written(&first.file, &(from..to + 1))])
            }
            false => self.searches(source, word, &[&first.file]),
        };
        let mut files: BTreeMap<&str, usize> = BTreeMap::new();
        for hit in unnamed {
            *files.entry(&hit.file).or_default() += 1;
        }
        let count = files.len();
        let counted = files.into_iter().take(COUNTED);
        let counted: Vec<String> = counted
            .map(|(file, lines)| format!("{} {lines}", file.escape_debug()))
            .collect();
        let others = match count.saturating_sub(COUNTED) {
            0 => String::new(),
            others => format!(", and {others} more files"),
        };
        format!(
            "- {} more lines, files with such: {count}. `{command}` goes on with the first of these. How many each file has: \
             {}{others}.\n",
            unnamed.len(),
            counted.join(", ")
        )
    }

    /// The whole functions on `places`, code before its tests, `most` at most and as many as `left` bytes take; and whether these
    /// are all.
    fn functions(
        &self,
        source: &mut Source<'_>,
        places: &Places,
        (most, mut left): (usize, usize),
    ) -> Result<(Vec<Wanted>, bool), Refusal> {
        let mut files: Vec<_> = places.iter().collect();
        files.sort_by_key(|(file, _)| (!source.is_code(file), file.is_test()));
        let mut is_all = files.len() <= LISTED;
        files.truncate(LISTED);
        source.texts(files.iter().map(|(file, _)| file.as_str()).collect())?;
        let mut found = Vec::new();
        for (file, lines) in files {
            let text = source.text(file)?.unwrap_or_default();
            let text: Vec<&str> = text.lines().collect();
            let text = Text(&text);
            for one in self.on(source, (file, &lines.keys().copied().collect()))? {
                let bodies = || one.around.reaches.changed.iter().map(|own| &own.body);
                // Their places say all of it already.
                let is_told = |body: &Range<u32>| {
                    body.clone().all(|line| lines.get(&line) == Some(&true))
                };
                if bodies().all(is_told) {
                    continue;
                }
                let size = bodies().map(|body| text.size(body)).sum::<usize>() + HEADS;
                match left.checked_sub(size) {
                    Some(rest) if found.len() < most => {
                        left = rest;
                        found.push(one);
                    }
                    _ => is_all = false,
                }
            }
        }
        Ok((found, is_all))
    }

    /// The short functions in `wanted`, where that is longer than what is `printed` at once.
    fn uncut(
        &self,
        source: &mut Source<'_>,
        wanted: &Wanted,
        printed: Printed,
    ) -> Result<Vec<Range<u32>>, Refusal> {
        let mut uncut = Vec::new();
        for own in &wanted.around.reaches.changed {
            let text = source.text(&own.at.file)?.unwrap_or_default();
            let text: Vec<&str> = text.lines().collect();
            let text = Text(&text);
            if text.size(&own.body) <= printed.part() / 2 {
                continue;
            }
            for item in self.index.on(&own.at.file, own.body.clone()).items {
                let bodies = self.index.alone(&item).reaches.changed;
                let bodies = bodies.into_iter().map(|one| one.body);
                uncut.extend(bodies.filter(|body| text.size(body) <= NEW));
            }
        }
        Ok(uncut)
    }

    /// The bytes that the code of `all` takes in an answer.
    fn size(&self, source: &mut Source<'_>, all: &[Wanted]) -> Result<usize, Refusal> {
        let own = || all.iter().flat_map(|one| &one.around.reaches.changed);
        let texts = source.texts(own().map(|own| &*own.at.file).collect())?;
        let texts: BTreeMap<&str, Vec<&str>> = texts
            .iter()
            .map(|(file, text)| (&**file, text.lines().collect()))
            .collect();
        let size = own().map(|own| {
            let text = texts.get(&*own.at.file).map_or(&[][..], Vec::as_slice);
            Text(text).size(&own.body)
        });
        Ok(size.sum())
    }

    /// What the names mean that are `asked` for, in the files that its places hold, each with its code and as much around it as
    /// `level` says, as far as `reader` lacks it.
    fn told(
        &self,
        asked: &CodeArgs,
        (level, printed): (Level, Printed),
        (histories, reader): (Histories, Option<&Reader>),
    ) -> Result<Told, Refusal> {
        let call = printed;
        let printed = printed.without(histories.text.len());
        let mut found = Found {
            told: self.begins(),
            ..Found::default()
        };
        let mut is_found = histories.is_found;
        let runner = SteadyGit::default();
        let lent = || LentRepo::empty(&runner, GIT)?.borrows_of(&self.folder);
        let (borrowed, _) = lent().map_err(Refusal::of)?;
        let of = (&self.tree, &*self.folder);
        let mut source = Source::of(of, borrowed, self.index.languages());
        let within = source.within(&asked.places, &here()?)?;
        let within = within.as_ref();
        for place in within.iter().flat_map(|within| &within.empty) {
            writeln!(found.told, "\n`--in {place}` holds no file here.").ok();
        }
        let place = within.map(Within::told).unwrap_or_default();
        let mut texts: Vec<&str> = Vec::new();
        // Those of the words that are the name of an item, and not its place.
        let mut names: Vec<Letters<'_>> = Vec::new();
        // The lists that are the outline of a file, each by its place among all.
        let mut outlines: Vec<(usize, Outline)> = Vec::new();
        let mut bared: Vec<Cow<'_, str>> = Vec::new();
        for word in &asked.names {
            let bare = source.without_marks(word, within);
            if bare.is_some() {
                writeln!(
                    found.told,
                    "\nNo line{place} holds `{word}`: it is looked for without the marks around it."
                )
                .ok();
            }
            bared.push(bare.map_or(Cow::Borrowed(word), Cow::Owned));
        }
        let mut words: Vec<(&str, Option<Meant>)> = Vec::new();
        for word in bared.iter().map(|word| &**word) {
            if asked.text {
                words.push((word, None));
                continue;
            }
            match self.each_named(word, within) {
                Some(sides) => {
                    writeln!(found.told, "\n`{word}` names several: each is told as a name, by the compiler's facts.").ok();
                    words.extend(
                        sides.into_iter().map(|(side, meant)| (side, Some(meant))),
                    );
                }
                None => words.push((word, Some(self.meant(word, within)))),
            }
        }
        let files = words.iter().filter_map(|(_, meant)| match meant {
            Some(Meant::File(file, _)) => Some(file.as_str()),
            _ => None,
        });
        // One that does not read says so where it is told.
        source.texts(files.collect()).ok();
        for (word, meant) in words {
            let Some(mut meant) = meant else {
                texts.push(word);
                continue;
            };
            let files = within.map(|one| &one.files);
            let written = self.index.read_as(word, files);
            let written = written.filter(|_| meant.is_item());
            let mut name = written.map_or(word, |written| written.name);
            // What its other lines are looked for by.
            let mut letters = Letters {
                text: name,
                lacks_users: false,
            };
            if written.is_some() && name != word {
                writeln!(
                    found.told,
                    "\n`{word}` is code: `{name}` is told, by the compiler's facts."
                )
                .ok();
            }
            if (word.ends_with('/')
                || Path::new(word)
                    .components()
                    .all(|part| part == Component::CurDir))
                && let Some(folder) = source.folder(word, &here()?)?
            {
                is_found = true;
                found.add_folder(self, &folder);
                continue;
            }
            is_found |= meant != Meant::Nothing;
            let lines = word.rsplit_once(':');
            let lines = lines.and_then(|(_, lines)| Asked::of(lines));
            let is_place = lines.is_some();
            if meant == Meant::Nothing
                && !is_place
                && let Some(nearest) = self.nearest(word, within)
            {
                is_found = true;
                name = Written::of(word).map_or(word, |written| written.name);
                let (of, last) = name.rsplit_once("::").unwrap_or(("", name));
                let none = format!("The index holds no `{name}`{place}");
                let with_part = self.with_part(&mut source, &nearest.owner, last)?;
                if with_part.is_none() && nearest.named.is_item() {
                    writeln!(found.told, "\n{none}. This has the name `{last}`:").ok();
                    letters.text = last;
                    name = last;
                    meant = nearest.named;
                } else {
                    // Code names it by its type alone, whatever path was typed before that.
                    let path = of.rsplit_once("::").map_or("", |(path, _)| path);
                    let part = name.strip_prefix(path).unwrap_or(name);
                    let part = part.trim_start_matches("::");
                    let is_told = match &nearest.owner {
                        Meant::One(one, _) => self.tells_parts(one),
                        Meant::Several(all) => {
                            all.iter().all(|one| self.tells_parts(one))
                        }
                        _ => false,
                    };
                    let may_be = match is_told {
                        true => "which is no variant and no field there",
                        false => "which may be a variant, a field or none at all",
                    };
                    writeln!(
                        found.told,
                        "\n{none}, {may_be}. `{of}` follows, with all who name it, whichever \
                         part they use, and behind it the other lines that hold `{part}`:"
                    )
                    .ok();
                    letters = Letters {
                        text: part,
                        lacks_users: true,
                    };
                    name = of;
                    meant = with_part.unwrap_or(nearest.owner);
                }
            }
            if meant.is_item()
                && !is_place
                && names.iter().all(|one| one.text != letters.text)
            {
                names.push(letters);
                if source.has_folder(word) {
                    let folder = self.command(&[&format!("{word}/")]);
                    writeln!(
                        found.told,
                        "\n`{word}` is a folder too: `{folder}` lists it."
                    )
                    .ok();
                }
            }
            let (listed, lists) = (found.listed.len(), found.lists.len());
            match meant {
                Meant::One(item, others) => {
                    let near = match lines {
                        Some(Asked::Line(line)) => Some(line),
                        _ => None,
                    };
                    let near = (&mut source, near);
                    found.add_one(self, (name, &place), (item, &others), near)?;
                }
                Meant::Several(all) => {
                    found.add_several(self, (name, &place), &all, &mut source)?;
                }
                Meant::Parts(all) => {
                    found.add_parts(self, (name, &place), &all, &mut source)?;
                }
                Meant::File(file, holds) => {
                    let text = source.text(&file).unwrap_or_else(|error| {
                        writeln!(
                            found.told,
                            "\nThe text of `{word}` is not told: {error}"
                        )
                        .ok();
                        None
                    });
                    let text = text.unwrap_or_default();
                    let text: Vec<&str> = text.lines().collect();
                    let text = Text(&text);
                    let all = text.trimmed(1..u32::MAX).map(|(from, to)| from..to);
                    if let Some(all) = all.as_ref().filter(|all| all.len() <= SHORT) {
                        found.items.push(self.lines(&file, all.clone()));
                        continue;
                    }
                    let lines = holds.iter().take(OUTLINE).map(|item| {
                        format!("{:>6}  `{}`, {}\n", item.at.line, item.name, item.what)
                    });
                    let lines = lines.collect();
                    let outline = Outline {
                        file,
                        holds,
                        lines: all,
                    };
                    let list = List {
                        title: format!("What {} holds", outline.file),
                        head: self.heads(&outline, 0),
                        count: outline.holds.len(),
                        lines,
                    };
                    outlines.push((found.lists.len(), outline));
                    found.lists.push(list);
                }
                Meant::Files(files) => {
                    let lines = files.iter().take(LISTED);
                    found.lists.push(List {
                        title: format!("Files that end with `{word}`{place}"),
                        head: format!(
                            "\n{} files end with `{word}`: ask for one by more of its path.\n",
                            files.len()
                        ),
                        count: files.len(),
                        lines: lines.map(|file| format!("- {file}\n")).collect(),
                    });
                }
                Meant::Nothing => match self.at_place(&mut source, word) {
                    // The others have their answers all the same.
                    Err(error) => {
                        writeln!(found.told, "\n`{word}` is not told: {error}").ok();
                    }
                    Ok(Some(code)) if code.is_empty() => {
                        writeln!(found.told, "\n`{word}`: no code stands there.").ok();
                    }
                    Ok(Some(code)) => {
                        is_found = true;
                        found.items.extend(code);
                    }
                    Ok(None) => match source.folder(word, &here()?)? {
                        Some(folder) => {
                            is_found = true;
                            writeln!(
                                found.told,
                                "\n`{word}` is a folder here: `{}` looks for the text.",
                                self.searches(&source, word, &[])
                            )
                            .ok();
                            found.add_folder(self, &folder);
                        }
                        None => texts.push(word),
                    },
                },
            }
            if found.listed.len() > listed || found.lists.len() > lists {
                let same = names.iter_mut().filter(|one| one.text == letters.text);
                same.for_each(|one| one.lacks_users = true);
            }
        }
        if !texts.is_empty() {
            let room = printed.part().min(OF_TEXTS);
            // The functions have the other half.
            let lines = (SEVERAL * texts.len()).min(room / 2);
            let (told, places) = self.holding(&source, &texts, (within, lines))?;
            let of_texts = room.saturating_sub(told.len());
            is_found |= !places.is_empty();
            if !places.is_empty() {
                found.told += BY_LETTERS;
            }
            found.told += &told;
            let lists = found.lists.iter().map(|list| list.text().len());
            let taken = found.told.len() + lists.sum::<usize>() + MORE.len();
            let named = self.size(&mut source, &found.items)?;
            let named = named + found.items.len() * HEADS;
            let left = printed.part().saturating_sub(taken + named).min(of_texts);
            let most = LISTED.saturating_sub(found.items.len());
            let (code, is_all) = self.functions(&mut source, &places, (most, left))?;
            if !is_all {
                writeln!(
                    found.told,
                    "\nNot each function of these places stands here: `{} <file>:<line>` prints one, of several places at once \
                     too.",
                    self.command(&[])
                )
                .ok();
            }
            found.items.extend(code.into_iter().map(|one| Wanted {
                head: format!("{}, by letters\n", one.head.trim_end()),
                ..one
            }));
        }
        if level.around || level.callers.takes(1) {
            for item in &mut found.items {
                item.around.cut(|files| source.texts(files))?;
            }
        }
        let (none, others) =
            self.elsewhere(&source, (&names, within), (&found, level))?;
        let Found {
            mut told,
            mut items,
            named,
            lists,
            listed: _,
        } = found;
        for item in &mut items {
            item.uncut = self.uncut(&mut source, item, printed)?;
        }
        let code = ByName::of(&items, (level, asked.goes_on(self)?), call, |files| {
            source.texts(files)
        })?;
        let above = match reader {
            Some(reader) => self
                .above(reader, &code.files().collect(), &runner)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "not known what was read, so all is printed");
                    CodeAbove::default()
                }),
            None => CodeAbove::default(),
        };
        // The code that was asked for goes before the lists, which are told by their heads at least.
        let for_lists = printed
            .part()
            .saturating_sub(told.len() + MORE.len() + FRAME + code.of_code(&above));
        let mut lists = List::within(lists, for_lists);
        for (nth, outline) in &outlines {
            if let Some(list) = lists.get_mut(*nth) {
                list.head = self.heads(outline, list.lines.len());
            }
        }
        let once = lists.iter().map(|list| list.text().len()).sum::<usize>()
            + histories.text.len();
        // How many others there are is always told, and their lines take what the code leaves.
        let heads = others.iter().map(|list| list.head.len()).sum::<usize>();
        let all = told.len() + once + MORE.len() + none.len() + heads;
        let has_look = !items.is_empty() || !lists.is_empty();
        let mut of_items = code.told(&above, Taken { all, once });
        let lists = of_items.lists(&above, lists);
        let taken = [&*told, &lists, &of_items.text, &none, SPARED, MORE];
        let taken = taken.iter().map(|part| part.len()).sum::<usize>();
        let left = printed.part().saturating_sub(taken);
        let others = List::within(others, left.min(ELSEWHERE + heads));
        let others = of_items.lists(&above, others);
        if of_items.spares() {
            told += SPARED;
        }
        told += &lists;
        told += &of_items.text;
        if !level.around && !named.is_empty() {
            told += MORE;
        }
        told += &none;
        told += &others;
        told += &histories.text;
        let look = has_look.then(|| of_items.look((&self.repo, &told), &code));
        Ok(Told {
            text: told,
            is_found,
            look,
        })
    }
}

/// A name by which the other lines are looked for that hold it.
#[derive(Clone, Copy)]
struct Letters<'w> {
    text: &'w str,
    /// Whether not each user of it is told: it is a part of a type, as a variant, or the name of one that is only listed.
    lacks_users: bool,
}

/// What the words of a call mean.
#[derive(Default)]
struct Found {
    /// What is said before all code.
    told: String,
    items: Vec<Wanted>,
    /// Those of the items that a name means alone.
    named: Vec<Listed>,
    lists: Vec<List>,
    /// Those that a list names, or counts.
    listed: Vec<Listed>,
}

impl Found {
    /// Whether the line of `hit` stands in what is told of these at this `level`, whole or by its place.
    fn tells(&self, hit: &Hit, level: Level) -> bool {
        let is_at = |at: &Place| at.line == hit.line && at.file == hit.file;
        let is_in = |at: &Place, body: &Range<u32>| {
            body.contains(&hit.line) && at.file == hit.file
        };
        let mut listed = self.listed.iter();
        let mut items = self.items.iter().map(|item| &item.around);
        listed.any(|one| is_at(&one.at))
            || items.any(|around| {
                let reaches = &around.reaches;
                let mut steps = (1..).zip(&reaches.steps);
                reaches.changed.iter().any(|own| is_in(&own.at, &own.body))
                    || reaches.users.iter().any(|user| is_at(&user.step.at))
                    || around.implemented.iter().any(|one| is_at(&one.at))
                    || around.declared.iter().any(|one| is_at(&one.at))
                    || steps.any(|(number, step)| {
                        let is_whole = level.callers.takes(number);
                        step.callers.iter().any(|Namer { step, .. }| {
                            (number == 1 && is_at(&step.at))
                                || (is_whole && is_in(&step.at, &step.body))
                        })
                    })
                    || level.around
                        && around
                            .tests
                            .nearest
                            .iter()
                            .any(|test| is_in(&test.step.at, &test.step.body))
            })
    }

    /// Whether one of its items is all of the `lines` of `file`.
    fn holds(&self, file: &str, lines: &Range<u32>) -> bool {
        let own = self
            .items
            .iter()
            .flat_map(|item| &item.around.reaches.changed);
        own.filter(|own| own.at.file == file)
            .any(|own| own.body.start <= lines.start && lines.end <= own.body.end)
    }

    /// Adds what `folder` holds.
    fn add_folder(&mut self, indexed: &Indexed, folder: &Folder) {
        let lines = folder.lines();
        self.lists.push(List {
            title: format!("What {} holds", folder.path),
            head: folder.head(&indexed.command(&[])),
            count: lines.len(),
            lines,
        });
    }

    /// Adds the one `item` that `word` means in `place`, beside `others` whose names end so; of a long constant the lines
    /// `near` one of it, where that is given.
    fn add_one(
        &mut self,
        indexed: &Indexed,
        (word, place): (&str, &str),
        (item, others): (Listed, &Vec<Listed>),
        (source, near): (&mut Source<'_>, Option<u32>),
    ) -> Result<(), Refusal> {
        if !others.is_empty() {
            let title = format!("Others whose names end with `{word}`{place}");
            self.lists.push(List {
                head: format!("\n{title}:\n"),
                title,
                count: others.len(),
                lines: others.listed(OTHERS),
            });
            self.listed.extend(others.iter().cloned());
        }
        let around = indexed.index.around(&item);
        let around = indexed.constant(source, (&item, near), around)?;
        if !self.named.contains(&item) {
            let mut wanted = indexed.wanted(&item, around);
            if let Some(line) = near {
                wanted.place = quoted(&format!("{}:{line}", item.at.file));
            }
            self.items.push(wanted);
            self.named.push(item);
            return Ok(());
        }
        // Of a long constant other lines may be asked for than those that stand already.
        for own in around.reaches.changed {
            if !self.holds(&own.at.file, &own.body) {
                self.items.push(indexed.lines(&own.at.file, own.body));
            }
        }
        Ok(())
    }

    /// Adds `all` that have a name which ends with `word` in `place`: whole where they are short, else a line for each.
    fn add_several(
        &mut self,
        indexed: &Indexed,
        (word, place): (&str, &str),
        all: &Vec<Listed>,
        source: &mut Source<'_>,
    ) -> Result<(), Refusal> {
        if let Some(whole) = indexed.few(source, all)? {
            writeln!(
                self.told,
                "\n{} have a name that ends with `{word}`{place}.",
                all.len()
            )
            .ok();
            for (item, one) in all.iter().zip(whole) {
                if !self.named.contains(item) {
                    self.named.push(item.clone());
                    self.items.push(one);
                }
            }
            return Ok(());
        }
        let head = format!(
            "\n{} have a name that ends with `{word}`{place}: ask for one by more of its name, by its file and line, or \
             with `--in <file or folder>`.\n",
            all.len()
        );
        self.lists.push(List {
            title: format!("What has a name that ends with `{word}`{place}"),
            head,
            count: all.len(),
            lines: all.listed(LISTED),
        });
        self.listed.extend(all.iter().cloned());
        Ok(())
    }

    /// Adds the variants and fields `all` that `word` means in `place`, each with its type and who names it, where the types are
    /// short or it is one alone, else a line for each.
    fn add_parts(
        &mut self,
        indexed: &Indexed,
        (word, place): (&str, &str),
        all: &[(Listed, TypePart)],
        source: &mut Source<'_>,
    ) -> Result<(), Refusal> {
        let is_few = all.len() <= LISTED;
        let types = all.iter().take(LISTED);
        let types = types.map(|(of, _)| indexed.wanted(of, indexed.index.alone(of)));
        let types: Vec<Wanted> = types.collect();
        if all.len() == 1 || (is_few && indexed.size(source, &types)? <= SEVERAL) {
            let parts = all.iter().map(|(of, part)| indexed.part(of, part));
            self.items.extend(parts);
            return Ok(());
        }
        let title = format!("Variants and fields called `{word}`{place}");
        let lines = all.iter().take(LISTED).map(|(of, part)| {
            let file = of.at.file.escape_debug();
            format!(
                "- `{}::{}` {file}:{}, {}\n",
                of.name, part.name, part.line, part.kind
            )
        });
        self.lists.push(List {
            head: format!(
                "\n{title}: {}. Ask for one by its type, as `<type>::{word}`, and who names it is told.\n",
                all.len()
            ),
            title,
            count: all.len(),
            lines: lines.collect(),
        });
        Ok(())
    }
}

/// How a text is looked for.
#[derive(Clone, Copy)]
enum Reads<'w> {
    /// Sign for sign.
    Text,
    /// So too, since nothing stands at one side of a `|` of it.
    Sided,
    /// As a choice.
    Choice,
    /// Sign for sign, since git reads no choice in it, for this reason.
    Unread(&'w str),
    /// In large or small letters, since no line holds it as it is written; and whether as a pattern.
    Loose(bool),
    /// Sign for sign, in large and small letters, for this reason why it is no pattern.
    NoPattern(&'w str),
    /// Sign for sign alone, since for this reason no other way was looked for.
    NotOtherwise(&'w str),
}

/// The lines that hold a text, by file, each with whether its place tells all of it.
type Places = BTreeMap<String, BTreeMap<u32, bool>>;

impl Indexed {
    /// Its files, by way of `runner`.
    pub(crate) fn source<'s>(
        &'s self,
        runner: &'s SteadyGit,
    ) -> Result<Source<'s>, Refusal> {
        let lent = LentRepo::empty(runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(&self.folder).map_err(Refusal::of)?;
        let of = (&self.tree, &*self.folder);
        Ok(Source::of(of, lent, self.index.languages()))
    }

    /// What `reader` has of `files`.
    fn above(
        &self,
        reader: &Reader,
        files: &BTreeSet<&str>,
        runner: &SteadyGit,
    ) -> Result<CodeAbove, Refusal> {
        reader.above((&self.repo, files), || {
            let (lent, _) = LentRepo::empty(runner, GIT)?.borrows_of(&self.folder)?;
            match &self.copy {
                Some(copy) => lent.borrows_too(copy),
                None => Ok(lent),
            }
        })
    }

    /// The code of each of `all` with who names it; none where the code is longer than [`SEVERAL`] bytes together.
    fn few(
        &self,
        source: &mut Source<'_>,
        all: &[Listed],
    ) -> Result<Option<Vec<Wanted>>, Refusal> {
        if all.len() > LISTED {
            return Ok(None);
        }
        let mut few = Vec::new();
        for item in all {
            let alone = self.constant(source, (item, None), self.index.alone(item))?;
            few.push(self.wanted(item, alone));
        }
        if self.size(source, &few)? > SEVERAL {
            return Ok(None);
        }
        // Who names one is read from the whole index for each, so not before its code is known to be short.
        for (item, one) in all.iter().zip(&mut few) {
            let around = self.index.around(item);
            *one = self.wanted(item, self.constant(source, (item, None), around)?);
        }
        Ok(Some(few))
    }
}

/// The place of `lines` of `file` and nothing around them: by one line alone somebody asks for all that it is in.
fn lines_at(file: &str, lines: &Range<u32>) -> String {
    format!("{file}:{}-{}", lines.start, lines.end.saturating_sub(1))
}

/// `word` as a shell reads it: whoever wrote the code chose a path, and a reader types the line.
fn quoted(word: &str) -> String {
    let quoted = shlex::try_quote(word);
    quoted.map_or_else(|_| "<name>".to_owned(), Cow::into_owned)
}

/// The folder that the command is typed in.
fn here() -> Result<PathBuf, Refusal> {
    env::current_dir().map_err(|error| Refusal::new(format!("co code: {error}")))
}

impl Within {
    /// The places, as a sentence names them behind what it looks for.
    fn told(&self) -> String {
        let mut told = match self.places.is_empty() {
            true => String::new(),
            false => format!(" in `{}`", self.places.join("`, `")),
        };
        let left_out: Vec<&str> = self.left_out.iter().map(|one| &*one.path).collect();
        if !left_out.is_empty() {
            let word = if told.is_empty() {
                "outside"
            } else {
                "without"
            };
            write!(told, " {word} `{}`", left_out.join("`, `")).ok();
        }
        told
    }

    /// All of them as they were typed, those too that leave something out.
    fn typed(&self) -> impl Iterator<Item = &str> {
        let left_out = self.left_out.iter().map(|one| &*one.typed);
        self.places.iter().map(String::as_str).chain(left_out)
    }
}

/// Which lines of a file somebody asks for.
enum Asked {
    /// All.
    File,
    /// One, for what stands there.
    Line(u32),
    /// These.
    Lines(Range<u32>),
}

impl Asked {
    /// The lines that `word` names, as `40` or `40-90`; none where it names none.
    fn of(word: &str) -> Option<Asked> {
        let Some((first, last)) = word.split_once('-') else {
            return word
                .parse()
                .ok()
                .filter(|line| *line < u32::MAX)
                .map(Asked::Line);
        };
        let lines = first.parse().ok()?..last.parse::<u32>().ok()?.checked_add(1)?;
        (!lines.is_empty()).then_some(Asked::Lines(lines))
    }

    /// The `lines` of `file` as somebody asks for them.
    fn written(file: &str, lines: &Range<u32>) -> String {
        match lines.len() {
            1 => format!("{file}:{}", lines.start),
            _ => format!("{file}:{}-{}", lines.start, lines.end - 1),
        }
    }
}

/// A file with code that is told by what it holds.
struct Outline {
    file: String,
    holds: Vec<Listed>,
    /// Its lines, without blank ones at both ends; none where its text is not there.
    lines: Option<Range<u32>>,
}

/// What holds some lines of a file.
#[derive(Default)]
struct Standing {
    /// The items that stand whole.
    items: Vec<Listed>,
    /// The first line of each piece of code that holds others of the lines, and the one behind its last.
    loose: Vec<(u32, u32)>,
    /// The lines of which neither is known.
    bare: Vec<u32>,
}

/// The lines of a file, counted from 1.
#[derive(Clone, Copy)]
struct Text<'t>(&'t [&'t str]);

impl Text<'_> {
    fn line(&self, line: u32) -> Option<&str> {
        let before = usize::try_from(line).ok()?.checked_sub(1)?;
        self.0.get(before).copied()
    }

    fn has(&self, line: u32) -> bool {
        self.line(line).is_some()
    }

    /// The bytes that `lines` take in an answer, each with its number and its end.
    fn size(&self, lines: &Range<u32>) -> usize {
        let lines = lines.clone().map_while(|line| self.line(line));
        lines.map(Printed::line).sum()
    }

    /// The first of `lines` and the one behind the last, without blank ones at both ends; none where all are blank.
    fn trimmed(&self, lines: Range<u32>) -> Option<(u32, u32)> {
        let there = lines.take_while(|line| self.has(*line));
        let mut full = there
            .filter(|line| self.line(*line).is_some_and(|text| !text.trim().is_empty()));
        let first = full.next()?;
        Some((first, full.last().unwrap_or(first) + 1))
    }
}

/// What the command prints.
struct Told {
    text: String,
    /// Whether one of the names means anything.
    is_found: bool,
    /// What its reader has with it; none where it holds neither code nor a list.
    look: Option<CodeLook>,
}

/// Items that are named by a line each.
trait InLines {
    /// The first `most` of them.
    fn listed(&self, most: usize) -> Vec<String>;
}

impl InLines for Vec<Listed> {
    fn listed(&self, most: usize) -> Vec<String> {
        let first = self.iter().take(most);
        first.map(|item| format!("- {item}\n")).collect()
    }
}

impl CodeArgs {
    /// The command that prints, as this one does, the places that are put behind it, of the same code as `indexed`. Each is told
    /// from the top of the clone, and below that it may name another file.
    fn goes_on(&self, indexed: &Indexed) -> Result<String, Refusal> {
        let callers = self.callers.map(|steps| steps.to_string());
        let callers = callers.iter().flat_map(|steps| ["--callers", steps]);
        let around = self.around.then_some("--around");
        let whole = self.whole.then_some("--whole");
        let below = here()?.below(&indexed.folder);
        let words: Vec<_> = callers.chain(around).chain(whole).collect();
        Ok(match below.is_some_and(|below| !below.is_empty()) {
            true => format!(
                "cd {} && {}",
                quoted(&indexed.folder.to_string_lossy()),
                indexed.command(&words)
            ),
            false => indexed.command(&words),
        })
    }
}

impl Command for CodeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        mut self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let elsewhere = match &self.at {
            None | Some(At::Here(_)) => self.leads_to(&here()?)?,
            Some(At::Of(..) | At::Begins(..) | At::Newest(..)) => None,
        };
        if let Some(clone) = &elsewhere {
            env::set_current_dir(clone).map_err(|error| {
                Refusal::new(format!("co code: {}: {error}", clone.display()))
            })?;
        }
        let folder = here()?;
        let own = |here: &Here| here.own(ctx).ok();
        let here_at = |at: Option<&str>| -> Result<Indexed, Refusal> {
            let indexed = Indexed::at(&folder, at, &ctx.company, own)?;
            let indexed = indexed.ok_or_else(Indexed::no_commit)?;
            Ok(Indexed {
                is_elsewhere: elsewhere.is_some(),
                ..indexed
            })
        };
        let indexed = match &self.at {
            Some(At::Here(commit)) => here_at(Some(commit))?,
            Some(at) => Indexed::asked(at, &folder, &ctx.company, own)?,
            // A history is of commits alone.
            None if self.names.is_empty() => here_at(Some("HEAD"))?,
            None => here_at(None)?,
        };
        let printed = Printed::of(ctx.company.env());
        let callers = match self.callers {
            Some(callers) => callers,
            None if self.around => ctx.company.build().review_length()?.callers_whole(),
            None => WholeSteps::UpTo(0),
        };
        let level = Level {
            callers,
            around: self.around,
        };
        let histories = match self.history.is_empty() {
            true => Histories::default(),
            false => {
                let most = match self.names.is_empty() {
                    true => printed.part(),
                    false => printed.part() / 2,
                };
                let room = most.saturating_sub(FRAME);
                match indexed.tree {
                    Tree::Folder => here_at(Some("HEAD"))?.histories(&self, room)?,
                    Tree::Commit(_) => indexed.histories(&self, room)?,
                }
            }
        };
        let reader = Reader::of(&ctx.company)?;
        let spared = reader.as_ref().filter(|_| !self.whole);
        let ran = spared.and_then(|reader| reader.answers.call());
        let Told {
            text,
            is_found,
            look,
        } = indexed.told(&self, (level, printed), (histories, spared))?;
        match reader {
            Some(Reader { looks, answers, .. }) => {
                let of_look = look.as_ref().map(|look| look.mark.clone());
                if let Some(Err(error)) = look.map(|look| look.write(&looks)) {
                    // Its reader has it all the same: it is printed once more.
                    tracing::warn!(%error, "what co code printed is not noted");
                }
                let kept = ran.map(|ran| {
                    let begins = Begins {
                        known_as: indexed.begins_as(),
                        text: indexed.begins(),
                    };
                    let rest = text.strip_prefix(&begins.text).unwrap_or(&text);
                    answers.keep(ran, (begins, rest, of_look), ctx.company.now())
                });
                match kept {
                    Some(Ok(())) => ctx.out.print(FOLLOWS)?,
                    Some(Err(error)) => {
                        tracing::warn!(%error, "the answer of co code is not kept, so it stands here");
                        ctx.out.print(Whole(text))?;
                    }
                    None => ctx.out.print(Whole(text))?,
                }
            }
            None => ctx.out.print(text)?,
        }
        Ok(match is_found {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }
}
