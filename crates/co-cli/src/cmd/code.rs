//! `co code`: code by its name, from the daemon's index of the repository in this folder.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    env,
    fmt::Write as _,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_callers::{
    Around,
    Index,
    Listed,
    MOST_TEXT,
    Meant,
    Shelf,
};
use co_core::{
    GitDir,
    IfThere as _,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    SteadyGit,
    WholeSteps,
};
use co_messages::queue::QueueCheck;
use co_review::{
    kept::{
        CodeAbove,
        CodeLook,
        Kept,
        Look,
    },
    reading::{
        ByName,
        List,
        Printed,
    },
};
use co_run::{
    LentError,
    LentRepo,
};
use co_store::roster::Session;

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
        hook::{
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
/// The most others of a name that stand beside the one that is printed.
const OTHERS: usize = 8;

/// What stands before code of which some is left out.
const SPARED: &str = "\nCode that stands in this conversation above is only named here, as `still the same as above`. Of what changed \
                      since, `+` came, `-` went, by its number then, and a line without a sign you had not read. Did you not read it \
                      yourself, as a subagent, or does this go into a pipe? `--whole` prints all.\n";

/// `co code <name>…`
#[derive(Debug, Args)]
pub struct CodeArgs {
    /// A name by its last parts, such as `start` or `Duties::start`; a file, whose outline is printed; or a line of one, as
    /// `src/duty.rs:40`. Several at once share the room of one output.
    #[arg(required = true, value_name = "NAME")]
    names: Vec<String>,
    /// Up to which step up the call stack callers stand whole: 0 for none, 1 for the direct ones, and so on, or `all`. A line
    /// tells where each one above calls. Default: what the settings say of a review.
    #[arg(long, value_name = "steps")]
    callers: Option<WholeSteps>,
    /// Print too what stands in this conversation already, from a review or an earlier `co code`: for a subagent, which has
    /// not read it, and for an output that goes into a pipe or a file.
    #[arg(long)]
    whole: bool,
}

/// What stands in the conversation that asks.
struct Reader {
    /// The folder of its looks.
    looks: PathBuf,
    seen: Seen,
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

/// The code of a clone with the index that tells who calls whom in it.
pub(crate) struct Indexed {
    folder: PathBuf,
    repo: Repo,
    /// The daemon's copy of its repository, which holds the commits of reviews; none where it keeps none.
    copy: Option<PathBuf>,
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
        let copy = StateCopies::of(company.state_dir()?).read_by(&here.repo);
        Ok(Some(Indexed {
            folder: here.clone,
            repo: here.repo,
            copy,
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

    /// What `names` mean, each with its code and callers whole up to the step `callers`, as far as `reader` lacks it.
    fn told(
        &self,
        names: &[String],
        (callers, printed): (WholeSteps, Printed),
        reader: Option<&Reader>,
    ) -> Result<Told, Refusal> {
        let mut told = self.begins();
        let mut items: Vec<Listed> = Vec::new();
        let mut lists: Vec<List> = Vec::new();
        let mut is_found = false;
        for word in names {
            let meant = self.meant(word);
            is_found |= meant != Meant::Nothing;
            match meant {
                Meant::One(item, others) => {
                    if !others.is_empty() {
                        let head = format!("\nOthers whose names end with `{word}`:\n");
                        lists.push(List {
                            title: format!("Others whose names end with `{word}`"),
                            count: others.len(),
                            text: head + &others.listed(OTHERS),
                        });
                    }
                    if !items.contains(&item) {
                        items.push(item);
                    }
                }
                Meant::Several(all) => {
                    let head = format!(
                        "\n{} have a name that ends with `{word}`: ask for one by more of its name, or by its file and line.\n",
                        all.len()
                    );
                    lists.push(List {
                        title: format!("What has a name that ends with `{word}`"),
                        count: all.len(),
                        text: head + &all.listed(LISTED),
                    });
                }
                Meant::File(file, holds) => {
                    let mut text = format!("\n{file} holds {}:\n", holds.len());
                    for item in holds.iter().take(OUTLINE) {
                        writeln!(
                            text,
                            "{:>6}  `{}`, {}",
                            item.at.line, item.name, item.what
                        )
                        .ok();
                    }
                    if holds.len() > OUTLINE {
                        writeln!(text, "- {} more", holds.len() - OUTLINE).ok();
                    }
                    lists.push(List {
                        title: format!("What {file} holds"),
                        count: holds.len(),
                        text,
                    });
                }
                Meant::Files(files) => {
                    let mut text =
                        format!("\n{} files end with `{word}`:\n", files.len());
                    for file in files.iter().take(LISTED) {
                        writeln!(text, "- {file}").ok();
                    }
                    lists.push(List {
                        title: format!("Files that end with `{word}`"),
                        count: files.len(),
                        text,
                    });
                }
                Meant::Nothing => told += &self.lacks(word),
            }
        }
        let items = items.iter().map(|item| {
            let head = format!("\n## `{}`, {}\n", item.name, item.what);
            (head, self.index.around(item))
        });
        let items: Vec<(String, Around)> = items.collect();
        let taken = told.len() + lists.iter().map(|list| list.text.len()).sum::<usize>();
        let code = ByName::of(&self.folder, &items, callers, (printed, taken))?;
        let runner = SteadyGit::default();
        let above = match reader {
            Some(reader) => reader
                .above((&self.repo, &code.files().collect()), || {
                    let (lent, _) =
                        LentRepo::empty(&runner, GIT)?.borrows_of(&self.folder)?;
                    match &self.copy {
                        Some(copy) => lent.borrows_too(copy),
                        None => Ok(lent),
                    }
                })
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "not known what was read, so all is printed");
                    CodeAbove::default()
                }),
            None => CodeAbove::default(),
        };
        let has_look = !items.is_empty() || !lists.is_empty();
        let mut of_items = code.told(&above);
        let lists = of_items.lists(&above, lists);
        if of_items.spares() {
            told += SPARED;
        }
        told += &lists;
        told += &of_items.text;
        let look = has_look.then(|| of_items.look((&self.repo, &told), &code));
        Ok(Told {
            text: told,
            is_found,
            look,
        })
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
        let callers = match self.callers {
            Some(callers) => callers,
            None => ctx.company.build().review_length()?.callers_whole(),
        };
        let reader = Reader::of(&ctx.company)?;
        let spared = reader.as_ref().filter(|_| !self.whole);
        let Told {
            text,
            is_found,
            look,
        } = indexed.told(&self.names, (callers, printed), spared)?;
        match reader {
            Some(Reader { looks, .. }) => {
                if let Some(Err(error)) = look.map(|look| look.write(&looks)) {
                    // Its reader has it all the same: it is printed once more.
                    tracing::warn!(%error, "what co code printed is not noted");
                }
                ctx.out.print(Whole(text))?;
            }
            None => ctx.out.print(text)?,
        }
        Ok(match is_found {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }
}
