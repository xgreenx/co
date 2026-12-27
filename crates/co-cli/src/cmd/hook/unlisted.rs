//! `hook stop`'s look at what a reply asks of the owner: while a sentence of it needs the owner and stands on no item
//! of their list, the turn goes on.

use std::{
    fmt,
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    ConfigError,
    Env,
    Home,
    MANAGER,
    OneLine as _,
    Refusal,
    System,
    daemon::{
        Daemon,
        Unanswered,
        ask,
    },
};
use co_messages::{
    awaited::{
        Item,
        ListRoute,
    },
    question::{
        Mine,
        MineRoute,
    },
};
use co_staff::{
    agent::{
        AgentError,
        Spent,
    },
    judge::{
        Judged,
        Verdict,
    },
};
use co_sys::{
    OwnFolder as _,
    PlainFile as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    Context,
    cmd::hook::{
        DEADLINE,
        lines::{
            Lines,
            LinesError,
        },
        post::Conversation,
    },
};

/// The table in the build folder.
pub const FILE: &str = "asks.toml";

/// `build/asks.toml`: whose replies the judge reads. A company without the file has none read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AsksToml {
    /// The roles whose turn is held until what they ask of the owner stands on the owner's list.
    holds: Vec<String>,
}

impl Unjudged {
    /// What the judge spent before it failed; none where it did not run or printed no result.
    fn spent(&self) -> Option<&Spent> {
        match self {
            Unjudged::Judge(error) => error.spent(),
            Unjudged::Table(_)
            | Unjudged::Refused(_)
            | Unjudged::Held(_)
            | Unjudged::List(_)
            | Unjudged::Room { .. } => None,
        }
    }
}

impl AsksToml {
    /// The table in `build`, read live.
    pub fn of(build: &Build) -> Result<AsksToml, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// Whether a member of `role` is held.
    pub fn holds(&self, role: Option<&str>) -> bool {
        role.is_some_and(|role| self.holds.iter().any(|held| held == role))
    }
}

/// Why a turn ended without the judge's word.
#[derive(Debug, Error)]
pub enum Unjudged {
    /// The table did not read.
    #[error(transparent)]
    Table(#[from] ConfigError),
    /// The home folder is not known, or the job was not counted.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// What the conversation was held on did not read or write.
    #[error(transparent)]
    Held(#[from] LinesError),
    /// The daemon did not say what stands on the owner's list, or what the member asked.
    #[error("the open items did not read: {0}")]
    List(#[source] Unanswered),
    /// The judge gave no answer.
    #[error("the judge: {0}")]
    Judge(#[from] AgentError),
    /// The judge's empty folder was not made.
    #[error("{}: {source}", path.display())]
    Room {
        /// The folder.
        path: PathBuf,
        /// What failed.
        source: io::Error,
    },
}

/// The log of the judged replies in the members' folder, a line for each, without a word of them.
const LOG: &str = "asks.jsonl";
/// The judge's empty folder in the members' folder.
const ROOM: &str = "judge";
/// How often in a row a turn is held at most, so that one ends whose member can put nothing more on the list.
const HOLDS: u32 = 3;

/// What a conversation's turn was last held on, kept until the owner's list covers it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldOn {
    /// The mark of the reply judged last: the same reply again is judged no second time.
    reply: u64,
    /// The sentences that stood on no item.
    sentences: Vec<String>,
    /// How often in a row the turn was held.
    times: u32,
}

impl HeldOn {
    /// A turn that ended with the reply of this mark: nothing of it holds the next one.
    fn ended(reply: u64) -> HeldOn {
        HeldOn {
            reply,
            ..HeldOn::default()
        }
    }
}

/// How a judged reply's turn went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Went {
    /// It ended: nothing of it waits on the owner off the list.
    Ended,
    /// It goes on.
    Held,
    /// It ended with sentences still open: the same reply came again, or the turn was held [`HOLDS`] times in a row.
    Repeated,
    /// It ended because the judge failed.
    Failed,
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JudgedReply {
    /// When.
    pub at: Timestamp,
    /// How its turn went.
    pub went: Went,
    /// How many sentences stood on no item.
    pub sentences: usize,
    /// The number or id of each open item that a sentence stood on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listed: Vec<String>,
    /// What the judge spent, in dollars at list price.
    pub usd: f64,
}

/// A reply whose turn may be held.
pub struct Unlisted {
    /// Whether its member puts items on the owner's list, as a manager does; any other asks the next role.
    lists: bool,
    lines: Lines,
    conversation: Conversation,
    reply: String,
    home: Home,
}

/// What a judged reply comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// How its turn goes.
    pub went: Went,
    /// The sentences that stand on no item.
    pub sentences: Vec<String>,
    /// Those that stand on one, each behind its number or id.
    pub listed: Vec<(String, String)>,
    /// What the judge spent; none where it was not asked.
    pub spent: Option<Spent>,
}

impl Unlisted {
    /// `reply`, the last words of `conversation`'s turn, where `build` holds its member's role; none elsewhere.
    pub fn of(
        build: &Build,
        home: Home,
        conversation: Conversation,
        reply: String,
    ) -> Result<Option<Unlisted>, Unjudged> {
        let lines = Lines::of(&home);
        let role = lines.role(&conversation)?;
        let held = AsksToml::of(build)?.holds(role.as_deref());
        Ok(held.then_some(Unlisted {
            lists: role.as_deref() == Some(MANAGER),
            lines,
            conversation,
            reply,
            home,
        }))
    }

    /// What the turn goes on with; none when it ends. A failure ends it, with its line in the log.
    pub(crate) fn asked(&self, ctx: &Context<'_>, daemon: &dyn Daemon) -> Option<String> {
        let outcome =
            ctx.company
                .members_dir()
                .map_err(Unjudged::from)
                .and_then(|members| {
                    self.judged(daemon, ctx.company.env(), &members.join(ROOM))
                });
        let (went, sentences, listed, spent) = match &outcome {
            Ok(outcome) => (
                outcome.went,
                outcome.sentences.as_slice(),
                outcome.listed.as_slice(),
                outcome.spent.as_ref(),
            ),
            Err(error) => {
                tracing::warn!(%error, "co hook stop: the reply was not judged");
                (Went::Failed, [].as_slice(), [].as_slice(), error.spent())
            }
        };
        if let Some(Err(error)) =
            spent.map(|spent| ctx.company.add_job(&spent.job(ctx.company.now())))
        {
            tracing::warn!(%error, "co hook stop: `co usage` does not count this judge");
        }
        let line = JudgedReply {
            at: ctx.company.now(),
            went,
            sentences: sentences.len(),
            listed: listed.iter().map(|(item, _)| item.clone()).collect(),
            usd: spent.map_or(0.0, |spent| spent.tokens.usd),
        };
        if let Err(error) = self.log(ctx, &line) {
            tracing::warn!(%error, "co hook stop: the judged reply is not in the log");
        }
        self.goes_on(went, sentences, listed)
    }

    /// What a turn that went so goes on with, for `sentences` that stand on no item, beside those `listed` on one; none
    /// where it ended.
    pub fn goes_on(
        &self,
        went: Went,
        sentences: &[String],
        listed: &[(String, String)],
    ) -> Option<String> {
        let open = Open {
            sentences,
            listed,
            lists: self.lists,
        };
        (went == Went::Held).then(|| open.to_string())
    }

    /// The judge's word on the reply and on what the turn was held on before, against the list `daemon` holds. The
    /// judge runs in the folder `room` for the caller whose environment is `parent`. The same reply again ends the turn
    /// unjudged, so no reply holds it twice, and no turn is held more than [`HOLDS`] times in a row.
    pub fn judged(
        &self,
        daemon: &dyn Daemon,
        parent: &Env,
        room: &Path,
    ) -> Result<Outcome, Unjudged> {
        let before = self.lines.held_on(&self.conversation)?;
        let mut mark = DefaultHasher::new();
        self.reply.hash(&mut mark);
        let reply = mark.finish();
        if before.reply == reply {
            self.lines
                .hold_on(&self.conversation, &HeldOn::ended(reply))?;
            return Ok(Outcome {
                went: match before.sentences.is_empty() {
                    true => Went::Ended,
                    false => Went::Repeated,
                },
                sentences: before.sentences,
                listed: Vec::new(),
                spent: None,
            });
        }
        let items: Vec<Item> =
            ask::<ListRoute>(daemon, &(), DEADLINE).map_err(Unjudged::List)?;
        let mut open: Vec<String> =
            items.iter().map(|item| Stood(item).to_string()).collect();
        // Another role's question goes to the next role first, and stands on the owner's list only once it gets there.
        if !self.lists {
            let mine: Vec<Mine> =
                ask::<MineRoute>(daemon, &(), DEADLINE).map_err(Unjudged::List)?;
            open.extend(
                mine.iter()
                    .map(|question| format!("{}: {}", question.id, question.what)),
            );
        }
        room.make_own().map_err(|source| Unjudged::Room {
            path: room.to_owned(),
            source,
        })?;
        let whole = before
            .sentences
            .iter()
            .map(String::as_str)
            .chain([self.reply.as_str()]);
        let judged = Judged {
            reply: &whole.collect::<Vec<_>>().join("\n"),
            open: &open,
        };
        let Verdict {
            asked,
            listed,
            spent,
        } = judged.verdict(&System::default(), &self.home, parent, room)?;
        let went = match before.times {
            _ if asked.is_empty() => Went::Ended,
            HOLDS.. => Went::Repeated,
            _ => Went::Held,
        };
        let held = match went {
            Went::Held => HeldOn {
                reply,
                sentences: asked.clone(),
                times: before.times + 1,
            },
            Went::Ended | Went::Repeated | Went::Failed => HeldOn::ended(reply),
        };
        self.lines.hold_on(&self.conversation, &held)?;
        Ok(Outcome {
            went,
            sentences: asked,
            listed,
            spent: Some(spent),
        })
    }

    fn log(&self, ctx: &Context<'_>, line: &JudgedReply) -> Result<(), Refusal> {
        let path = ctx.company.members_dir()?.join(LOG);
        let refused =
            |e: &dyn fmt::Display| Refusal::new(format!("{}: {e}", path.display()));
        let line = serde_json::to_vec(line).map_err(|e| refused(&e))?;
        path.append_line(line).map_err(|e| refused(&e))
    }
}

/// An item of the owner's list as the judge reads it: its number, then all that tells what the owner does on it.
struct Stood<'i>(&'i Item);

impl fmt::Display for Stood<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Item {
            n,
            what,
            details,
            link,
            ..
        } = self.0;
        write!(f, "{n}: {}", what.one_line())?;
        if let Some(details) = details {
            if let Some(task) = &details.task {
                write!(f, " | task: {task}")?;
            }
            write!(f, " | stands: {}", details.step.one_line())?;
            write!(
                f,
                " | the owner does: {}",
                details.act.join("; ").one_line()
            )?;
            let answers: Vec<String> = details
                .choices
                .iter()
                .map(|choice| choice.say.to_string())
                .collect();
            if !answers.is_empty() {
                write!(f, " | answers: {}", answers.join("; ").one_line())?;
            }
        }
        match link {
            Some(link) => write!(f, " | ends with: {link}"),
            None => Ok(()),
        }
    }
}

/// What the member reads when the turn goes on.
struct Open<'s> {
    sentences: &'s [String],
    listed: &'s [(String, String)],
    /// Whether the member puts items on the owner's list.
    lists: bool,
}

impl fmt::Display for Open<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("The owner still has to act on this, and it stands on no item of their list:\n")?;
        for sentence in self.sentences {
            writeln!(f, "> {sentence}")?;
        }
        for (item, sentence) in self.listed {
            writeln!(f, "Not this, which item {item} asks already: {sentence}")?;
        }
        if !self.lists {
            return f.write_str(
                "Ask each before the turn ends: `co ask <task> \"<the question, or what they do>\" --why \"<the \
                 situation>\"`, with a `--choice` for each answer. It goes to whom your role escalates to, who answers or \
                 passes it on.",
            );
        }
        f.write_str(
            "Put each on the list before the turn ends: `co wait add \"<what they do>\" --act \"<the act>\"` for an act \
             alone, with `--recommend` and a `--choice` for each answer for a decision, with `--pr <link>` for a merge. \
             `co wait list` shows what stands there.",
        )
    }
}
