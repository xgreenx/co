//! `co pr take` and `co change take`: a review taken; `co pr leave` and `co change leave`: one given back.

use std::{
    collections::BTreeSet,
    fmt,
    fs,
    io,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    ChangeName,
    CodeAt,
    NamesChange as _,
    PullRequestRef,
    Refusal,
    ReviewLength,
    Scope,
    Sha,
    WholeSteps,
    daemon::ask,
};
use co_github::{
    GitHub as _,
    Mirrors,
    Source,
};
use co_messages::queue::QueueCheck;
use co_review::{
    change::Checkout,
    findings::{
        COMPONENT,
        FINDING,
        GOES_OUT,
    },
    kept::{
        Given,
        Kept,
        Look,
        mark,
    },
    reading::{
        Beside,
        Part,
        Printed,
        Reading,
    },
    summary::SummaryOf,
};
use co_session::shown::ShownCall;
use co_store::{
    action::{
        Act,
        Action,
        NamedAction,
    },
    store::Store,
    task::Tasks as _,
};
use co_watch::calls::{
    LeaveRoute,
    TakeRoute,
    Taken,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    StateArgs,
    diff::{
        DiffArgs,
        Reader,
        ToRead,
    },
    form::{
        Forms,
        Written,
    },
    latest::Latest,
};
use crate::{
    Checked,
    Command,
    Company,
    Context,
    Output,
    cmd::{
        callers::Here,
        code::Shelves,
        daemon::copies::StateCopies,
        doers::FetchesAs as _,
        hook::{
            long::Whole,
            longrun::KeepsChat,
            post::Conversation,
            seen::{
                Lost,
                Seen,
            },
        },
        msg::{
            ANSWER,
            Print,
        },
    },
};

/// How long the opening of a review waits for the daemon's copy, and then for each git there: the other chats wait for it too.
const COPIED: Duration = Duration::from_secs(10);

/// Take a review: the seat of this change that is open to your role, or without a link the one that has waited longest.
/// It prints what the ask says that you get for it, and your verdict ends that ask. It prints the change of a pull
/// request whole, what it rests on, and the form of its review, which lies in a file that `co verdict <link>` hands in.
/// Where that is more than one review takes, the change comes as its plain diff alone.
/// What is longer than one command prints comes in parts, and the first names the commands for the others. A second
/// time, for a review of yours that takes longer, it keeps the seat for as long again, and writes the form anew with
/// all that you filled in and that is still asked.
#[derive(Debug, Args)]
pub struct SeatArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: Option<ChangeName>,
    /// Print this part of what the take of the pull request had to say, from 2 on, or one again: it takes nothing.
    #[arg(long, value_name = "n", requires = "url")]
    part: Option<NonZeroUsize>,
    /// Print all of the change, whatever this conversation read of it: for a subagent, which read nothing of what its session
    /// did.
    #[arg(long, requires = "url", conflicts_with = "part")]
    whole: bool,
    /// Print all of the change with callers whole up to this step up the call stack, in place of the level of the settings: 0
    /// for their places alone, 1 for the direct callers, 2 and so on, or all. A change that comes as its plain diff has none.
    #[arg(long, value_name = "level", requires = "url", conflicts_with = "part")]
    callers: Option<WholeSteps>,
}

/// The head of the form in what a take says.
const FORM: &str = "\n## The form of your review\n\n";
/// The other entries that a reviewer fills in.
const ANSWERS: &str = "- `own`, `traces`: one `file:line` or a reason in words in `shown`; `answers`: `held` true, or `finding` with its number";
/// How many of the next parts are named by their commands.
const NAMED: usize = 3;

/// What the writer of a review adds to its form, each entry as the form takes it.
pub(crate) struct ToAdd;

impl fmt::Display for ToAdd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "What you add to the form:\n- `findings`: {FINDING}\n- `components`: {COMPONENT}"
        )
    }
}

/// One part of what a take says, as it is printed.
struct Told<'p> {
    pr: &'p PullRequestRef,
    part: &'p Part,
    length: ReviewLength,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { pr, part, length } = self;
        let Part {
            text,
            number,
            of,
            size,
        } = part;
        let tokens = length.tokens_in(usize::try_from(*size).unwrap_or(usize::MAX));
        write!(f, "The review of {pr}: about {tokens} tokens, ")?;
        match of {
            1 => f.write_str("all of them here.\n")?,
            _ => writeln!(f, "in {of} parts. This is part {number}.")?,
        }
        f.write_str(text)?;
        if !text.ends_with('\n') {
            f.write_str("\n")?;
        }
        if number == of {
            return Ok(());
        }
        let mut next: Vec<String> = (number + 1..=*of)
            .take(NAMED)
            .map(|part| format!("`co pr take {pr} --part {part}`"))
            .collect();
        if number + NAMED < *of {
            next.push(format!("and so on up to `--part {of}`"));
        }
        writeln!(
            f,
            "This was part {number} of {of}. The review needs all of them, so run these now, side by side, a call for each: {}",
            next.join(", ")
        )
    }
}

/// What a reviewer has of a request by an earlier look.
struct Earlier {
    /// The file of what the conversation that asks was given; none outside of one, where nothing is kept.
    kept: Option<PathBuf>,
    /// The last look that it has whole.
    look: Option<Look>,
    /// Every look that it was given, in their order.
    looks: Vec<Look>,
    /// That the whole is told though there was a look, and why; else empty.
    lost: String,
    /// Whether the commit was printed to this conversation, and nothing compacted it since. Outside of one nothing tells who read
    /// it.
    printed: bool,
    /// Whether the reader asks for the whole all the same.
    aside: bool,
}

impl Earlier {
    /// Of `pr`, which is at `head` now. Of a conversation that is compacted now, the marks `stays` name the parts that it keeps.
    fn of(
        place: &Company<'_>,
        forms: &Forms<'_>,
        (pr, head): (&PullRequestRef, &Sha),
        stays: Option<&BTreeSet<String>>,
    ) -> Result<Earlier, Refusal> {
        let conversation = Conversation::of_env(place.env());
        let mut earlier = Earlier {
            kept: None,
            look: None,
            looks: Vec::new(),
            lost: String::new(),
            printed: conversation.is_none(),
            aside: false,
        };
        let Some(conversation) = conversation else {
            return Ok(earlier);
        };
        let kept = Kept::read(earlier.kept.insert(forms.kept(pr, &conversation)?));
        let Some(Kept { looks }) = kept else {
            return Ok(earlier);
        };
        earlier.looks = looks;
        let printed = earlier.looks.last().is_some_and(|last| last.head == *head);
        earlier.printed = printed;
        let seen = Seen::of(place.home()?, &conversation).compacted_to(stays);
        for look in earlier.looks.iter().rev() {
            match seen.holds(look) {
                Ok(()) => {
                    earlier.look = Some(look.clone());
                    earlier.lost.clear();
                    earlier.printed = printed;
                    break;
                }
                Err(why) => {
                    earlier.printed &= !matches!(why, Lost::Compacted);
                    earlier.lost = look.told_whole(&why);
                }
            }
        }
        Ok(earlier)
    }

    /// What the text rests on.
    fn base(&self) -> Option<&Look> {
        self.look.as_ref().filter(|_| !self.aside)
    }

    /// Whether the conversation holds a look at `head`.
    fn holds(&self, head: &Sha) -> bool {
        self.look.as_ref().is_some_and(|look| look.head == *head)
    }

    /// What is written down once the conversation is given `look`, which `rests` on the earlier one or stands alone; none outside
    /// of a conversation.
    /// The earlier one stays beside one that was asked for whole: a subagent may read that, of which its session has nothing.
    fn keeps(self, look: Look, rests: bool) -> Option<Keeps> {
        let path = self.kept?;
        let mut looks = match self.look.is_some() && (rests || self.aside) {
            true => self.looks,
            false => Vec::new(),
        };
        looks.push(match &self.look {
            Some(before) if rests => look.resting_on(before),
            _ => look,
        });
        let kept = Kept { looks };
        Some(Keeps { path, kept })
    }
}

/// What a conversation was given of a review, and the file that says so.
#[derive(Serialize, Deserialize)]
pub(crate) struct Keeps {
    path: PathBuf,
    kept: Kept,
}

impl Keeps {
    /// Writes it down.
    pub(crate) fn write(&self) -> io::Result<()> {
        self.kept.write(&self.path)
    }
}

/// Who reads what a take prints.
#[derive(Clone, Copy)]
enum Reads<'c> {
    /// The member that runs it, all of the change where `whole` says so or `callers` names a level.
    Member {
        whole: bool,
        callers: Option<WholeSteps>,
    },
    /// A chat that it is laid into afterwards, which may fail. The daemon prints it, which alone writes to the copies that readers
    /// open. Where the chat is compacted now, `stays` has the marks of the parts of reviews that it keeps.
    Chat {
        copies: &'c Mirrors,
        stays: Option<&'c BTreeSet<String>>,
    },
}

/// How a reader comes to all else that the repository holds at the commit under review.
struct Code<'c> {
    /// Whether the daemon has a copy of the repository.
    has_copy: bool,
    at: CodeAt<'c>,
}

impl fmt::Display for Code<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Code { has_copy, at } = self;
        writeln!(
            f,
            "{at}\nIt lists a folder by its path with a `/` behind it, reads files that are no code too, and `--history <what>` \
             tells which commits changed a name, a file or a text."
        )?;
        match has_copy {
            true => Ok(()),
            false => writeln!(
                f,
                "Type it in a clone of {}, of which there is no copy here.",
                at.repo
            ),
        }
    }
}

/// The text that a take gave.
#[derive(Default)]
struct Gave {
    /// What is written down once a chat holds it.
    keeps: Option<Keeps>,
    /// The first line of each of a coworker's words that stand in it.
    words: Vec<String>,
    /// The commit under review; none where `co code` can't read it.
    head: Option<Sha>,
    /// Whether it tells only what is new to who has the look before.
    rests: bool,
}

/// What a take prints for a chat.
pub(crate) struct Prints {
    /// Each part, by a call of its own. None where the change or its form could not be printed.
    pub(crate) calls: Vec<ShownCall>,
    /// What is written down once the chat holds them.
    pub(crate) keeps: Option<Keeps>,
    /// The first line of each of a coworker's words that stand in them: the conversation has those from then on.
    pub(crate) words: Vec<String>,
    /// The commit of the pull request that they are about; none where `co code` can't read it.
    pub(crate) head: Option<Sha>,
    /// Whether they tell only what is new to a chat that has the look before.
    pub(crate) rests: bool,
}

impl Written {
    /// What stands behind the change: the form of the review, how it is handed in, and how other `code` reads. With `by_names`
    /// something of the change stands by its name alone.
    fn behind(
        &self,
        pr: &PullRequestRef,
        code: &Code<'_>,
        by_names: bool,
    ) -> Result<String, Refusal> {
        let but = match by_names {
            true => ", but for what is named there with the command that prints it",
            false => "",
        };
        let path = self.path.display();
        let filled = fs::read_to_string(&self.path)
            .map_err(|e| Refusal::new(format!("{path} does not read: {e}")))?;
        let lacks = match self.lacks.as_str() {
            "" => String::new(),
            lacks => format!(
                "It may lack a trace of the change: `co pr take {pr}` writes it anew and keeps what you filled in.\n{lacks}"
            ),
        };
        let line = self.line().map(|line| {
            format!("With nothing to change, one call does it without an edit:\n{line}\n")
        });
        let round = self.open_round().map(|round| {
            format!(
                "Round {round} of it is open: `co verdict {pr}` prints its question.\n"
            )
        });
        let goes_out = match self.is_coworkers() {
            true => format!(
                "- A coworker opened this request, and a team lead sends them the findings. Each says {GOES_OUT}\n"
            ),
            false => String::new(),
        };
        Ok(format!(
            "{FORM}Your review's form: {path}\n{}{lacks}{filled}\nFill in that file, then `co verdict \
             {pr} --last` hands it in and ends your turn: write nothing behind it. Leave `--last` out where you go on.\n{}{}{ToAdd}\n{ANSWERS}\n{goes_out}The diff stands above{but}, so run no `gh pr diff` and no `co pr diff`.\n{code}",
            self.look_again(),
            round.unwrap_or_default(),
            line.unwrap_or_default(),
        ))
    }
}

impl Forms<'_> {
    /// The `part` of the text of `pr` as it is printed again: without the form at its end, which its reviewer may have filled
    /// in since. None where it has none.
    fn again(&self, pr: &PullRequestRef, part: &Part) -> Option<Part> {
        let at = part.text.find(FORM)?;
        let text = format!(
            "{}{FORM}It was printed before, and lies in {} as you left it.\n",
            &part.text[..at],
            self.path(pr).display()
        );
        Some(Part {
            text,
            ..part.clone()
        })
    }

    /// Whether the conversation that asks was compacted behind what it was given of `pr`, and holds no look at `head` whole any
    /// more; also where what it was given does not read. Not outside of a conversation, nor in one that was given nothing of `pr`.
    pub(crate) fn is_lost(
        &self,
        place: &Company<'_>,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<bool, Refusal> {
        let Some(conversation) = Conversation::of_env(place.env()) else {
            return Ok(false);
        };
        let looks = match Kept::known(&self.kept(pr, &conversation)?) {
            Ok(Some(Kept { looks })) => looks,
            Ok(None) => return Ok(false),
            Err(error) => {
                tracing::warn!(%error, %pr, "what its reviewer was given does not read");
                return Ok(true);
            }
        };
        let seen = Seen::of(place.home()?, &conversation);
        let mut is_compacted = false;
        // The last one may have been for a subagent, whose conversation this is not.
        for look in looks.iter().rev() {
            match seen.holds(look) {
                Ok(()) if look.head == *head => return Ok(false),
                Ok(()) => {}
                Err(Lost::Compacted) => is_compacted = true,
                Err(Lost::Unseen) => {}
                Err(Lost::Unread(error)) => return Err(Refusal::of(error)),
            }
        }
        Ok(is_compacted)
    }

    /// How long the transcript of the conversation that asks is now; none outside of one, or where that is not known.
    fn length(place: &Company<'_>) -> Option<u64> {
        let conversation = Conversation::of_env(place.env())?;
        let seen = Seen::of(place.home().ok()?, &conversation);
        let length = seen.length();
        length
            .inspect_err(|error| {
                tracing::debug!(%error, "how long a transcript is does not read");
            })
            .ok()
    }

    /// The marks of each part of the text of `pr`, as it is printed first and again.
    fn marks(
        &self,
        pr: &PullRequestRef,
        length: ReviewLength,
    ) -> io::Result<Vec<BTreeSet<String>>> {
        let folder = self.text(pr);
        let parts = (1..)
            .filter_map(NonZeroUsize::new)
            .map(|number| Reading::part(&folder, number));
        let parts = parts.map_while(Result::transpose).map(|part| {
            part.map(|part| {
                let again = self.again(pr, &part);
                let told = [Some(&part), again.as_ref()].into_iter().flatten();
                let told = told.map(|part| Told { pr, part, length }.to_string());
                told.map(|told| mark(&told)).collect()
            })
        });
        parts.collect()
    }

    /// Prints the part `number` of what the take of `pr` said, as it lies in their folder.
    fn prints(
        &self,
        out: &mut dyn Output,
        pr: &PullRequestRef,
        (number, length): (NonZeroUsize, ReviewLength),
    ) -> Result<(), Refusal> {
        let folder = self.text(pr);
        let part = Reading::part(&folder, number).map_err(Refusal::of)?;
        let Some(part) = part else {
            return Err(Refusal::new(format!(
                "there is no part {number} of {pr}: `co pr take {pr}` prints the first and names the others."
            )));
        };
        let left = Reading::unprinted(&folder).map_err(Refusal::of)?;
        let again = self.again(pr, &part);
        let part = again
            .filter(|_| !left.contains(&part.number))
            .unwrap_or(part);
        let told = Told {
            pr,
            part: &part,
            length,
        };
        out.print(Whole(told.to_string()))?;
        Reading::prints(&folder, part.number).map_err(Refusal::of)
    }
}

impl SeatArgs {
    /// Prints what the member of `place` reads of the review that it `taken` has, with the asks `owed` at it: of a pull request
    /// the first part. What a chat is given is written down by whoever lays it there. None where the change or its form could not
    /// be printed.
    fn tells(
        (place, store): (&Company<'_>, &Store),
        out: &mut dyn Output,
        (taken, owed): (Taken, &str),
        by: Reads<'_>,
    ) -> Result<Option<Gave>, Refusal> {
        let (whole, callers) = match by {
            Reads::Member { whole, callers } => (whole || callers.is_some(), callers),
            Reads::Chat { .. } => (false, None),
        };
        let Taken {
            change,
            said,
            reads,
            action,
            moves: _,
        } = taken;
        let role = action.as_ref().and_then(Action::reviewed);
        // The seat is taken by now, and the review can go on without it.
        let summary = action
            .as_ref()
            .and_then(|review| {
                SummaryOf::of_action(store.reading(), review)
                    .inspect_err(|error| {
                        tracing::warn!(%error, "how far a review was does not read");
                    })
                    .ok()
            })
            .flatten();
        let said = format!("{said}\n{owed}").trim_end().to_owned();
        let writes = action
            .as_ref()
            .is_some_and(|action| matches!(action.act, Act::Draft { .. }));
        // Whoever writes a design reviews nothing: there is no change to read, and no form.
        let pr = match &change {
            ChangeName::PullRequest(pr) if !writes => pr,
            _ => {
                out.print(format_args!("{said}\n"))?;
                return Ok(Some(Gave::default()));
            }
        };
        // The seat is taken: without a text or a form its review is given all the same.
        let printed = Printed::of(place.env());
        let given = Forms::of(place, store, None).and_then(|forms| {
            let github = place.github()?.with_reserve();
            let source = Source::github(place.build().fetches_as());
            // Its text and its form are of one commit.
            let pull =
                github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
            let form = forms.written(&pull, (&github, &source))?;
            Ok((forms, pull, form, github))
        });
        let (forms, pull, mut form, github) = match given {
            Ok(given) => given,
            Err(why) => {
                out.print(format_args!(
                    "{said}\nThe change and its form are not here: {why}\n`co pr take {pr}` tries again, and `co pr diff {pr}` \
                     prints the change.\n"
                ))?;
                return Ok(None);
            }
        };
        let copy = StateCopies::of(place.state_dir()?).read_by(&pr.repo);
        let holds = |commits: &[&Sha]| {
            let copy = copy.as_ref();
            copy.is_some_and(|copy| Checkout::at(copy.clone()).holds_all(commits))
        };
        let head = pull.head_sha.clone();
        let commits: Vec<&Sha> = [&head].into_iter().chain(&pull.base_sha).collect();
        // A review is printed within seconds of its push, before the copy follows it. The change is read there then, too.
        if let Reads::Chat { copies, .. } = by
            && copy.is_some()
            && !holds(&commits)
        {
            // Without it `co code` fetches what the copy lacks, and git reads in a clone.
            match copies.of(&pr.repo).within(COPIED).adds(&commits) {
                Ok(true) => {}
                Ok(false) => {
                    tracing::info!(%pr, "the copy that readers open is being made: the head of a review comes later");
                }
                Err(error) => {
                    tracing::warn!(%pr, %error, "the copy that readers open lacks the head of a review");
                }
            }
        }
        let is_indexed = copy.as_ref().is_some_and(|copy| {
            let here = Here {
                clone: copy.clone(),
                repo: pr.repo.clone(),
            };
            let read = place.state_dir().and_then(|state| {
                Shelves::of(&here, &state, None).can_read(&head)
            });
            read.unwrap_or_else(|error| {
                tracing::warn!(%pr, %error, "whether the code under review has an index is not known");
                false
            })
        });
        let read = is_indexed.then(|| head.clone());
        let holding = copy.as_deref().filter(|_| holds(&[&head]));
        let role = role.map(|(_, role)| role);
        let reader = Reader::of(role, callers, holding);
        let code = Code {
            has_copy: copy.is_some(),
            at: CodeAt {
                repo: &pr.repo,
                commit: &head,
            },
        };
        // At a first look they come behind the verdict, so that nothing leads its reader.
        let listing = store.tasks().map_err(Refusal::of)?;
        let task = listing.task_of(&change.subject());
        let is_again = role
            .zip(task)
            .is_some_and(|(role, task)| task.is_read_again(pr, role));
        let stays = match by {
            Reads::Chat { stays, .. } => stays,
            Reads::Member { .. } => None,
        };
        let words = match is_again {
            true => Some(Latest::words(place, &github, pr, stays)?),
            false => None,
        };
        let words = words.filter(|words| !words.is_empty());
        let since = words.as_ref().map_or_else(String::new, |words| {
            format!(
                "## What is new on the request\n\n{}\n",
                words.ahead(&pr.to_string())
            )
        });
        let told = |words: &Option<Latest>| match (by, words) {
            // It lies there only once the daemon has laid it.
            (Reads::Chat { .. }, Some(words)) => {
                words.headings().map(str::to_owned).collect()
            }
            (Reads::Member { .. }, Some(words)) => {
                words.is_told();
                Vec::new()
            }
            (_, None) => Vec::new(),
        };
        let facts = StateArgs::facts(place, pr, &pull.head_sha).unwrap_or_default();
        let folder = forms.text(pr);
        let first = Reading::part(&folder, NonZeroUsize::MIN).map_err(Refusal::of)?;
        let earlier = Earlier {
            aside: whole,
            ..Earlier::of(place, &forms, (pr, form.head()), stays)?
        };
        let has = match by {
            Reads::Member { .. } => earlier.printed,
            // What was printed for a chat may never have been laid there.
            Reads::Chat { .. } => earlier.holds(form.head()),
        };
        if form.again && first.is_some() && !whole && has {
            let last = form.behind(pr, &code, false)?;
            out.print(format_args!(
                "{said}\n{facts}{since}The change at this commit was printed to you before: `co pr take {pr} --part 1` prints it again, and `co pr take {pr} --whole` all of the change.\n{last}"
            ))?;
            return Ok(Some(Gave {
                keeps: None,
                words: told(&words),
                head: read,
                rests: true,
            }));
        }
        // A conversation without an earlier look has nothing that a change since its member's verdict could rest on.
        let anew = earlier.kept.is_some() && earlier.look.is_none();
        let reads = match whole || anew {
            true => Scope::Whole,
            false => reads,
        };
        // Whoever has the look before knows more than it says.
        let summary = summary.filter(|_| earlier.look.is_none());
        let summary =
            summary.map_or_else(String::new, |of| format!("How far it was, {of}\n\n"));
        let said = format!("{code}\n{}{said}\n\n{facts}{summary}{since}", earlier.lost);
        let follows = form.behind(pr, &code, false)?.len();
        let text = DiffArgs::to_read(
            place,
            pull,
            (&said, reads),
            (printed, follows),
            (reader, earlier.base()),
        );
        let (text, by_names, given) = match text {
            Ok(ToRead {
                reading,
                scope,
                look,
                rests,
                by_names,
            }) => (reading, by_names, Some((scope, look, rests))),
            Err(why) => {
                let about = format!(
                    "{said}The change does not read: {why}\n`co pr diff {pr}` prints it.\n"
                );
                let text = Reading::of(&about, "", &Beside::default(), printed);
                (text, false, None)
            }
        };
        // A take that is cut off here finds no text of an earlier commit when it is run again.
        Reading::remove(&folder).map_err(Refusal::of)?;
        if let Some((scope, ..)) = &given {
            form.gives(*scope)?;
        }
        let text = text.ending(&form.behind(pr, &code, by_names)?, printed);
        text.write(&folder).map_err(Refusal::of)?;
        let length = place.build().review_length()?;
        let mut gave = given.is_some().then(|| Gave {
            keeps: None,
            words: Vec::new(),
            head: read.clone(),
            rests: false,
        });
        if let Some((_, look, rests)) = given {
            let look = Look {
                parts: forms.marks(pr, length).map_err(Refusal::of)?,
                given: match by {
                    Reads::Chat { .. } => stays.map(|_| Given::Relaid),
                    Reads::Member { .. } => Forms::length(place).map(Given::At),
                },
                ..look
            };
            let keeps = earlier.keeps(look, rests);
            match by {
                Reads::Chat { .. } => {
                    gave = Some(Gave {
                        keeps,
                        words: Vec::new(),
                        head: read,
                        rests,
                    });
                }
                Reads::Member { .. } => {
                    // Without it the next take prints the whole.
                    if let Some(Err(error)) = keeps.map(|keeps| keeps.write()) {
                        tracing::warn!(%pr, %error, "what is printed is not kept");
                    }
                }
            }
        }
        forms.prints(out, pr, (NonZeroUsize::MIN, length))?;
        let words = told(&words);
        Ok(gave.map(|gave| Gave { words, ..gave }))
    }

    /// What `co pr take` and `co change take` print to the member of `place`, who has the review `taken` and the asks `owed` at
    /// it, for a chat that it is laid into. The commits under review come into the one of `copies` that readers open. Where the
    /// chat is compacted now, `stays` has the marks of the parts of reviews that it keeps.
    pub(crate) fn opened(
        (place, store): (&Company<'_>, &Store),
        (taken, owed): (Taken, &str),
        (copies, stays): (&Mirrors, Option<&BTreeSet<String>>),
    ) -> Result<Prints, Refusal> {
        let change = taken.change.clone();
        let kind = match &change {
            ChangeName::PullRequest(_) => "pr",
            ChangeName::Number(_) => "change",
        };
        let command = format!("co {kind} take {change}");
        let mut out = Vec::new();
        let by = Reads::Chat { copies, stays };
        let gave = SeatArgs::tells((place, store), &mut out, (taken, owed), by)?;
        let Some(Gave {
            keeps,
            words,
            head,
            rests,
        }) = gave
        else {
            return Ok(Prints {
                calls: Vec::new(),
                keeps: None,
                words: Vec::new(),
                head: None,
                rests: false,
            });
        };
        let shown = |command: String, out: Vec<u8>| {
            let printed = String::from_utf8(out).map_err(Refusal::of)?;
            Ok::<_, Refusal>(ShownCall { command, printed })
        };
        let mut calls = vec![shown(command.clone(), out)?];
        let ChangeName::PullRequest(pr) = &change else {
            return Ok(Prints {
                calls,
                keeps,
                words,
                head,
                rests,
            });
        };
        let forms = Forms::of(place, store, None)?;
        let length = place.build().review_length()?;
        let left = Reading::unprinted(&forms.text(pr)).map_err(Refusal::of)?;
        for number in left.into_iter().filter_map(NonZeroUsize::new) {
            let mut out = Vec::new();
            forms.prints(&mut out, pr, (number, length))?;
            calls.push(shown(format!("{command} --part {number}"), out)?);
        }
        Ok(Prints {
            calls,
            keeps,
            words,
            head,
            rests,
        })
    }
}

impl Command for SeatArgs {
    /// Someone else's request waits for it, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        if let Some(number) = self.part {
            let Some(ChangeName::PullRequest(pr)) = &self.url else {
                return Err(Refusal::new("only the text of a pull request has parts."));
            };
            let forms = Forms::of(place, store, None)?;
            let length = place.build().review_length()?;
            forms.prints(&mut *ctx.out, pr, (number, length))?;
            return Ok(ExitCode::SUCCESS);
        }
        let taken = ask::<TakeRoute>(place.daemon()?, &self.url, ANSWER)?;
        if taken.moves {
            ctx.out.print(format_args!(
                "{}\nThis chat goes on with that review in the conversation of the review, so do nothing for it in this one. End \
                 your turn now: a message starts you there.\n",
                taken.said
            ))?;
            match KeepsChat::told_by(place.daemon()?, ANSWER) {
                Some(keeps) => ctx.out.print(format_args!("{keeps}\n"))?,
                None => place.note_last_act(),
            }
            return Ok(ExitCode::SUCCESS);
        }
        place.given(store, taken.action.clone());
        let owed = taken.action.clone().map(NamedAction::Key);
        let owed = owed.map(|action| place.owed_at(&action)).transpose()?;
        let owed = owed.unwrap_or_default();
        let by = Reads::Member {
            whole: self.whole,
            callers: self.callers,
        };
        SeatArgs::tells((place, store), &mut *ctx.out, (taken, &owed), by)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Give back a review that you took: its seat is open to your role again at once, and at this commit you hear no more of it.
#[derive(Debug, Args)]
pub struct SeatLeaveArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: ChangeName,
}

impl Command for SeatLeaveArgs {
    /// Its role waits for the seat, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let said = ask::<LeaveRoute>(ctx.company.daemon()?, &self.url, ANSWER)?;
        ctx.out.print(format_args!("{said}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
