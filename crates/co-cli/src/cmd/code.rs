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
    OnLines,
    Place,
    Shelf,
    What,
    is_script,
};
use co_core::{
    Ancestry as _,
    Done,
    GitDir,
    Home,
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
        PlainRead,
    },
    reading::{
        Block,
        Blocks,
        ByName,
        Cuts as _,
        Level,
        Outside,
        Printed,
        Wanted,
    },
};
use co_run::{
    LentError,
    LentRepo,
};
use co_store::roster::Session;
use serde::{
    Deserialize,
    Serialize,
};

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
/// The most bytes that all histories of one call take.
const HISTORIES: usize = 28_000;
/// The bytes of a function's heads beside its code.
const HEADS: usize = 300;
/// The bytes of a block of lines beside its code: its heads, and what says that it is cut.
const FRAME: usize = 1_000;

/// What stands behind code that is told without all that is around it.
const MORE: &str = "\n`--callers 1` prints the callers whole, and `--around` adds the types, the tests and what it calls.\n";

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
    /// listed; or any other text, as it is written, or a choice such as `one|other`, read as `git grep -P` does; where no line
    /// holds it so, in other letters and as a pattern. A name that is also a folder is the folder with a `/` at its end.
    /// Several at once share the room of one output. A name and a single line bring the places that call it. A name of several
    /// places brings the whole functions where these are short, else a line for each. A text brings a line for each place, then
    /// the whole functions while there is room; in a file that is no code, such as `Cargo.toml` or one of Terraform, the whole
    /// block. A repository without an index is read by git alone. Behind the code of a name stand the other lines that hold it,
    /// such as those of a comment, a string or a manifest. A whole path, or one that begins with `..`, is read in the clone that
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
        Ok(Some(Reader::in_conversation(
            company.home()?,
            &conversation,
        )))
    }

    /// That of `conversation`.
    pub(crate) fn in_conversation(home: &Home, conversation: &Conversation) -> Reader {
        Reader {
            looks: home.cache(LOOKS).join(conversation.as_str()),
            seen: Seen::of(home, conversation),
            answers: Answers::of(home, conversation),
        }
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
            } else if let Some(Kept { before, last }) = Kept::read(&path) {
                for look in [Some(last), before].into_iter().flatten() {
                    looks.push((look.parts.clone(), (since, Had::Request(look))));
                }
            }
        }
        let mut looks = self.seen.still(looks).map_err(Refusal::of)?;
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
    pub(crate) fn last(&self) -> Result<Option<Index>, Refusal> {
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

    /// The newest commit of the branch or tag `name` of `repo`, as GitHub has it now: the daemon's copy may be behind.
    fn newest(
        (repo, name): (&Repo, &str),
        company: &Company<'_>,
    ) -> Result<Sha, Refusal> {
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
                index: Index::blank(head),
                is_blank: true,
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
            tree,
            is_named: false,
            is_elsewhere: false,
            differ,
            _at_hand: at_hand,
        })
    }

    /// Whether no index tells of it.
    pub(crate) fn is_blank(&self) -> bool {
        self.is_blank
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
        if self.meant(word, None) != Meant::Nothing || source.has_folder(word) {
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
        Wanted {
            head: format!("\n## `{}`, {}\n", item.name, item.what),
            around,
            command: self.command(&[]),
            place: quoted(&format!("{}:{}", item.at.file, item.at.line)),
        }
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
        let place = Asked::written(file, &lines);
        Wanted {
            head: format!("\n## {}\n", place.escape_debug()),
            command: self.command(&[]),
            place: quoted(&place),
            around: self.index.lines_alone(file, lines),
        }
    }

    /// The `lines` of `file` as one block. A short function at an end of them is whole. Those past `room` bytes are left out,
    /// and the text says which command prints them.
    fn block(
        &self,
        source: &mut Source<'_>,
        (file, lines): (&str, Range<u32>),
        room: usize,
    ) -> Result<(String, Vec<Wanted>), Refusal> {
        let text = source.text(file)?.unwrap_or_default();
        let text: Vec<&str> = text.lines().collect();
        let text = Text(&text);
        let Some((mut from, mut to)) = text.trimmed(lines) else {
            return Ok((String::new(), Vec::new()));
        };
        for item in self.index.on(file, [from, to - 1]).items {
            let whole = self.index.alone(&item).reaches.changed;
            let whole = whole.into_iter().map(|own| own.body);
            for body in whole.filter(|body| text.size(body) <= NEW) {
                (from, to) = (from.min(body.start), to.max(body.end));
            }
        }
        let mut size = 0;
        let fits = (from..to).take_while(|line| {
            size += text.size(&(*line..line + 1));
            size <= room
        });
        // One line that is longer than all of the room is told as such.
        let end = fits.last().map_or(from + 1, |last| last + 1);
        let mut told = String::new();
        if end < to {
            let rest = Asked::written(file, &(end..to));
            let command = self.command(&[&rest]);
            writeln!(
                told,
                "\n{} lines are left out: `{command}` prints them.",
                to - end
            )
            .ok();
        }
        Ok((told, vec![self.lines(file, from..end)]))
    }

    /// What the place `word` names, a file or lines of one that the index does not tell by itself, within `room` bytes; none where
    /// it is no such.
    fn at_place(
        &self,
        source: &mut Source<'_>,
        word: &str,
        room: usize,
    ) -> Result<Option<(String, Vec<Wanted>)>, Refusal> {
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
            Asked::File => self.block(source, (&file, 1..u32::MAX), room),
            Asked::Lines(lines) => self.block(source, (&file, lines), room),
            Asked::Line(line) => {
                let found = self.on(source, (&file, &BTreeSet::from([line])))?;
                Ok((String::new(), found))
            }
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
    /// of the names without such, and a list for each other one, with the command that prints all.
    fn elsewhere(
        &self,
        source: &Source<'_>,
        (names, within): (&[&str], Option<&Within>),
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
        let Lines { mut hits, unread } = source.search(Sought::Names(names), within)?;
        if let Some(why) = unread {
            writeln!(
                told,
                "\nWhich other lines hold `{}`{place} is not told: {why}",
                names.join("`, `")
            )
            .ok();
            return Ok((told, lists));
        }
        hits.retain(|hit| !found.tells(hit, level));
        for name in names {
            let own = hits.iter().filter(|hit| hit.text.contains(name));
            let mut own: Vec<&Hit> = own.collect();
            if own.is_empty() {
                writeln!(told, "\nNo other line{place} holds `{name}`.").ok();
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
        let room = ByName::room(level, printed);
        // Blocks of lines share it: what one takes, the next ones lack.
        let mut left = room.saturating_sub(FRAME);
        let mut texts: Vec<&str> = Vec::new();
        // Those of the words that are the name of an item, and not its place.
        let mut names: Vec<&str> = Vec::new();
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
        let words = bared.iter().map(|word| &**word);
        let words =
            words.map(|word| (word, (!asked.text).then(|| self.meant(word, within))));
        let words: Vec<(&str, Option<Meant>)> = words.collect();
        let files = words.iter().filter_map(|(_, meant)| match meant {
            Some(Meant::File(file, _)) => Some(file.as_str()),
            _ => None,
        });
        // One that does not read says so where it is told.
        source.texts(files.collect()).ok();
        for (word, meant) in words {
            let Some(meant) = meant else {
                texts.push(word);
                continue;
            };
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
            if matches!(meant, Meant::One(..) | Meant::Several(_))
                && !is_place
                && !names.contains(&word)
            {
                names.push(word);
                if source.has_folder(word) {
                    let folder = self.command(&[&format!("{word}/")]);
                    writeln!(
                        found.told,
                        "\n`{word}` is a folder too: `{folder}` lists it."
                    )
                    .ok();
                }
            }
            match meant {
                Meant::One(item, others) => {
                    let near = match lines {
                        Some(Asked::Line(line)) => Some(line),
                        _ => None,
                    };
                    let near = (&mut source, near);
                    found.add_one(self, (word, &place), (item, &others), near)?;
                }
                Meant::Several(all) => {
                    found.add_several(self, (word, &place), &all, &mut source)?;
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
                    let short = all.as_ref().filter(|all| all.len() <= SHORT);
                    let short = short.map(|all| (all, text.size(all) + FRAME));
                    if let Some((all, size)) = short.filter(|(_, size)| *size <= left) {
                        left -= size;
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
                Meant::Nothing => match self.at_place(
                    &mut source,
                    word,
                    // With next to none left it is told that it has no room beside the others.
                    if left > FRAME { left } else { room },
                ) {
                    // The others have their answers all the same.
                    Err(error) => {
                        writeln!(found.told, "\n`{word}` is not told: {error}").ok();
                    }
                    Ok(Some((_, code))) if code.is_empty() => {
                        writeln!(found.told, "\n`{word}`: no code stands there.").ok();
                    }
                    Ok(Some((rest, code))) => {
                        is_found = true;
                        found.told += &rest;
                        let size = self.size(&mut source, &code)? + FRAME;
                        left = left.saturating_sub(size);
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
        }
        if !texts.is_empty() {
            // The functions have the other half.
            let lines = (SEVERAL * texts.len()).min(room / 2);
            let (told, places) = self.holding(&source, &texts, (within, lines))?;
            is_found |= !places.is_empty();
            found.told += &told;
            let lists = found.lists.iter().map(|list| list.text().len());
            let taken = found.told.len() + lists.sum::<usize>() + MORE.len();
            let named = self.size(&mut source, &found.items)?;
            let named = named + found.items.len() * HEADS;
            let left = room.saturating_sub(taken + named);
            let most = LISTED.saturating_sub(found.items.len());
            let (code, is_all) = self.functions(&mut source, &places, (most, left))?;
            if !is_all {
                writeln!(
                    found.told,
                    "\nNot each function of these places has room here: `{} <file>:<line>` prints one, of several places at once \
                     too.",
                    self.command(&[])
                )
                .ok();
            }
            found.items.extend(code);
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
        let left = items.split_off(items.len().min(LISTED)).len();
        if left > 0 {
            writeln!(
                told,
                "\n{left} more places are left out: ask for fewer at once."
            )
            .ok();
        }
        let for_lists = printed
            .part()
            .saturating_sub(told.len() + MORE.len() + FRAME);
        let mut lists = List::within(lists, for_lists);
        for (nth, outline) in &outlines {
            if let Some(list) = lists.get_mut(*nth) {
                list.head = self.heads(outline, list.lines.len());
            }
        }
        let taken =
            told.len() + lists.iter().map(|list| list.text().len()).sum::<usize>();
        // How many others there are is always told, and their lines take what the code leaves.
        let heads = others.iter().map(|list| list.head.len()).sum::<usize>();
        let taken = taken + MORE.len() + none.len() + heads;
        let code =
            ByName::of(&items, level, (printed, taken), |files| source.texts(files))?;
        let above = match reader {
            Some(reader) => self
                .above(reader, &code.files().collect(), &runner)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "not known what was read, so all is printed");
                    CodeAbove::default()
                }),
            None => CodeAbove::default(),
        };
        let has_look = !items.is_empty() || !lists.is_empty();
        let mut of_items = code.told(&above);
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
        if !self.named.contains(&item) {
            let around = indexed.index.around(&item);
            let around = indexed.constant(source, (&item, near), around)?;
            self.items.push(indexed.wanted(&item, around));
            self.named.push(item);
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
                "\n{} have a name that ends with `{word}`{place}. Each stands here without what is around it.",
                all.len()
            )
            .ok();
            self.items.extend(whole);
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

/// What a plain command showed, and what belongs to it.
pub(crate) struct Plain<'p> {
    /// The id of its call.
    pub(crate) call: &'p str,
    /// The lines that it showed.
    pub(crate) read: PlainRead,
    /// The names that it searched for.
    pub(crate) names: &'p [String],
    /// Whether the places that use such a name are told too.
    pub(crate) callers: bool,
}

/// What is told beside the answer of a plain command.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Beside {
    /// The mark of the look that holds what its reader has with the answer.
    pub(crate) read: Option<String>,
    /// That of the look with what they have with the text.
    pub(crate) shown: Option<String>,
    /// A name that was searched for and that is one item of the index.
    pub(crate) knows: Option<String>,
    /// The text; empty where nothing is new.
    pub(crate) text: String,
}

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

    /// The first of `names` that is one item alone.
    pub(crate) fn knows(&self, names: &[String]) -> Option<String> {
        let mut names = names.iter();
        let known = names.find(|name| matches!(self.meant(name, None), Meant::One(..)));
        known.cloned()
    }

    /// The files that `paths` name, as somebody types them in the folder `from`, each with its text: those with code alone.
    pub(crate) fn texts(
        &self,
        source: &mut Source<'_>,
        (paths, from): (&BTreeSet<String>, &Path),
    ) -> Result<BTreeMap<String, String>, Refusal> {
        let mut asked = Vec::new();
        for path in paths {
            if !source.is_code(path) {
                continue;
            }
            asked.push(match Path::new(path).below(&self.folder) {
                Some(below) => (below, &*self.folder),
                None => (path.clone(), from),
            });
        }
        let asked: Vec<(&str, &Path)> =
            asked.iter().map(|(path, from)| (&**path, *from)).collect();
        // One ask for all: at a commit each is a call of git.
        source.reads(&asked)?;
        let mut texts = BTreeMap::new();
        for (path, from) in asked {
            if let Some(file) = source.file(path, from)?
                && let Some(text) = source.text(&file)?
            {
                texts.insert(file, text);
            }
        }
        Ok(texts)
    }

    /// What belongs to what a plain command showed, within `room` bytes: each function of which it showed a part, whole, and the
    /// code of each name. What its `reader` has whole already is only named.
    pub(crate) fn beside(
        &self,
        Plain {
            call,
            read,
            names,
            callers,
        }: Plain<'_>,
        source: &mut Source<'_>,
        (room, reader): (usize, &Reader),
    ) -> Result<Beside, Refusal> {
        let level = Level {
            callers: WholeSteps::UpTo(0),
            around: false,
        };
        let mut found = Found::default();
        for word in names {
            match self.meant(word, None) {
                Meant::One(item, others) if callers => {
                    let near = (&mut *source, Some(item.at.line));
                    found.add_one(self, (word, ""), (item, &others), near)?;
                }
                Meant::One(item, _) if !found.named.contains(&item) => {
                    let around = self.index.alone(&item);
                    let around =
                        self.constant(source, (&item, Some(item.at.line)), around)?;
                    found.items.push(self.wanted(&item, around));
                    found.named.push(item);
                }
                Meant::Several(all) if all.len() <= LISTED => {
                    found.add_several(self, (word, ""), &all, source)?;
                }
                // A name of so many tells nothing, and neither does a file.
                Meant::One(..)
                | Meant::Several(_)
                | Meant::File(..)
                | Meant::Files(_)
                | Meant::Nothing => {}
            }
        }
        // Where it showed most stands first: what comes last may find no room.
        let mut cut: Vec<(usize, Wanted, Option<Listed>)> = Vec::new();
        for (file, shown) in read.lines() {
            let lines = shown.iter().filter_map(|line| u32::try_from(*line).ok());
            let text = source.text(file)?.unwrap_or_default();
            let Standing { items, loose, .. } = self.standing((file, &text), lines);
            for (from, to) in loose {
                let there = (from..to).filter_map(|line| usize::try_from(line).ok());
                let has = there.filter(|line| shown.contains(line)).count();
                if has < (from..to).len() {
                    cut.push((has, self.lines(file, from..to), None));
                }
            }
            for item in items {
                let bodies = self.index.alone(&item).reaches.changed;
                let lines = bodies.into_iter().flat_map(|own| own.body);
                let lines = lines.filter_map(|line| usize::try_from(line).ok());
                // What stands above its first line, as its comment, is worth no text of its own.
                let first = usize::try_from(item.at.line).unwrap_or_default();
                let (has, lacks): (Vec<usize>, Vec<usize>) =
                    lines.partition(|line| shown.contains(line));
                if lacks.iter().any(|line| *line >= first) {
                    let around = self.index.alone(&item);
                    cut.push((has.len(), self.wanted(&item, around), Some(item)));
                }
            }
        }
        cut.sort_by_key(|(shown, ..)| Reverse(*shown));
        for (_, wanted, item) in cut {
            if item.as_ref().is_none_or(|item| !found.named.contains(item)) {
                found.items.push(wanted);
                found.named.extend(item);
            }
        }
        let Found {
            told, items, lists, ..
        } = found;
        let begins = format!(
            "The whole functions of which that shows a part, by `{}`{}.\n",
            self.command(&[]),
            match callers {
                true => format!(
                    "; who calls whom is read at {}",
                    self.index.commit().short_sha()
                ),
                false => String::new(),
            }
        );
        let room = room.saturating_sub(begins.len() + told.len());
        // They leave half of the room to code.
        let lists = List::within(lists, room / 2);
        let of_lists: usize = lists.iter().map(|list| list.text().len()).sum();
        let printed = Printed::said(None);
        let code = ByName::of(&items, level, (printed, 0), |files| source.texts(files))?
            .beside(&read, room.saturating_sub(of_lists));
        let of_read = CodeLook::of_read(&self.repo, call, &read);
        of_read.write(&reader.looks).map_err(Refusal::of)?;
        let beside = Beside {
            read: Some(of_read.mark.clone()),
            knows: self.knows(names),
            ..Beside::default()
        };
        let runner = SteadyGit::default();
        let mut above = self.above(reader, &code.files().collect(), &runner)?;
        above.add_code(of_read);
        let mut of_items = code.told(&above);
        let lists = lists.into_iter().filter(|list| above.lacks(list));
        let lists = of_items.lists(&above, lists.collect());
        if told.is_empty() && lists.is_empty() && of_items.text.is_empty() {
            return Ok(beside);
        }
        let text = format!("{begins}{told}{}{lists}", of_items.text);
        let look = of_items.look((&self.repo, &text), &code);
        look.write(&reader.looks).map_err(Refusal::of)?;
        Ok(Beside {
            shown: Some(look.mark),
            text,
            ..beside
        })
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

    /// The code of each of `all` with nothing around it; none where it is longer than [`SEVERAL`] bytes together.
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
            let around = self.index.alone(item);
            let around = self.constant(source, (item, None), around)?;
            few.push(self.wanted(item, around));
        }
        Ok((self.size(source, &few)? <= SEVERAL).then_some(few))
    }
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
            let indexed = indexed.ok_or_else(|| {
                Refusal::new("co code: this clone has no commit yet".to_owned())
            })?;
            Ok(Indexed {
                is_elsewhere: elsewhere.is_some(),
                ..indexed
            })
        };
        let named = |repo: &Repo, commit: &Sha| {
            Indexed::named((repo, commit), &folder, &ctx.company, own)
        };
        let indexed = match &self.at {
            Some(At::Of(repo, commit)) => named(repo, commit)?,
            Some(At::Begins(repo, short)) => {
                let commit = Indexed::whole_id((repo, short), &folder, &ctx.company)?;
                named(repo, &commit)?
            }
            Some(At::Newest(repo, name)) => {
                named(repo, &Indexed::newest((repo, name), &ctx.company)?)?
            }
            Some(At::Here(commit)) => here_at(Some(commit))?,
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
                let room = most.saturating_sub(FRAME).min(HISTORIES);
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
