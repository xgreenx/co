//! `co msg inbox`, `unread`, `prompt`, `show` and `read`: what a session is told, and what it marks read.

use super::{
    ANSWER,
    Mail,
    Print as _,
};
use crate::piped::Output;
use clap::Args;
use co_core::{
    Home,
    Refusal,
    daemon::{
        Daemon,
        Unanswered,
        ask,
    },
};
use co_messages::{
    envelope::{
        Delivery,
        InboxAsk,
        InboxRoute,
        MessageId,
        PromptRoute,
        ReadRoute,
        Received,
        ShowRoute,
        StandsRoute,
    },
    messages::Prompt as Delivered,
    msg::shown::{
        Footer,
        Header,
        Shown as Carried,
    },
    queue::QueueCheck,
};
use co_review::fresh::{
    FreshAsk,
    FreshRoute,
    RelaidRoute,
    Shortened,
    ShortenedRoute,
    ShortensRoute,
};
use co_session::summon::Summon;
use std::{
    fmt,
    io::Write,
    path::Path,
    process::ExitCode,
    time::Duration,
};

/// What an inbox read through a filter ends with.
const UNMARKED: &str = "\nNone of these is marked read, since this output goes through a pipe or to /dev/null: they come \
                        whole with your next tool call.\n";

/// `co msg inbox`.
#[derive(Debug, Args)]
pub struct Inbox {
    /// Every message to or from this session, read or not.
    #[arg(long)]
    pub all: bool,
}

impl Inbox {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let daemon = mail.daemon;
        let inbox = InboxAsk {
            all: self.all,
            ..InboxAsk::default()
        };
        let messages = ask::<InboxRoute>(daemon, &inbox, ANSWER)?;
        let co = mail.home.co();
        let shown = if messages.is_empty() {
            "no unread messages\n".to_owned()
        } else {
            messages
                .iter()
                .map(|message| Shown { message, co: &co }.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        mail.out.print(shown)?;
        // Marked once printed: a message whose print failed or whose reader left stays unread, and so does one a filter may
        // have dropped.
        if !self.all && !messages.is_empty() && !mail.out.left() {
            if mail.filtered {
                mail.out.print(UNMARKED)?;
                return Ok(ExitCode::SUCCESS);
            }
            let ids: Vec<MessageId> = messages
                .into_iter()
                .map(|m| m.message.envelope.id)
                .collect();
            mail.note_read(&ask::<ReadRoute>(daemon, &ids, ANSWER)?);
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// `co msg unread`.
#[derive(Debug, Args)]
pub struct Unread {
    /// The co command the session runs; the member's own by default.
    #[arg(long)]
    pub co: Option<String>,
}

impl Unread {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let messages = ask::<InboxRoute>(mail.daemon, &InboxAsk::default(), ANSWER)?;
        let line = if messages.is_empty() {
            "no unread messages".to_owned()
        } else {
            let co = match self.co {
                Some(co) => co,
                None => mail.home.co().display().to_string(),
            };
            let ids: Vec<String> = messages
                .iter()
                .map(|m| m.message.envelope.id.to_string())
                .collect();
            Summon {
                ids: ids.iter().map(String::as_str).collect(),
                co: &co,
            }
            .to_string()
        };
        mail.out.print(format_args!("{line}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co msg prompt`.
#[derive(Debug, Args)]
pub struct Prompt {
    /// Print the messages themselves, for a session that runs this in the background.
    #[arg(long, conflicts_with = "clears")]
    pub text: bool,
    /// The caller's conversation, for a program that can shorten it: once it is longer than its role's may be, the line has
    /// `compact`.
    #[arg(long, value_name = "CONVERSATION")]
    pub clears: Option<String>,
}

impl Prompt {
    /// Whether `conversation` is too long; never while the owner's hold or a person's stop stands.
    fn shortens(conversation: String, daemon: &dyn Daemon) -> Result<bool, Unanswered> {
        if ask::<StandsRoute>(daemon, &(), ANSWER)?.is_some() {
            return Ok(false);
        }
        let asked = FreshAsk {
            conversation: conversation.clone(),
            clears: true,
        };
        ask::<FreshRoute>(daemon, &asked, ANSWER)?;
        ask::<ShortensRoute>(daemon, &conversation, ANSWER)
    }

    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with. A refusal is the empty prompt: the mod asks again on its
    /// next ring.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let compact = self
            .clears
            .map(|conversation| Prompt::shortens(conversation, mail.daemon));
        let compact = compact.transpose().unwrap_or_else(|error| {
            tracing::warn!(%error, "whether the conversation is too long was not read");
            None
        });
        let (mut prompt, whole) = match ask::<PromptRoute>(mail.daemon, &(), ANSWER) {
            Ok(Delivery::Carries(messages)) => (Delivered::naming(&messages), messages),
            Ok(Delivery::Wait(wait)) => (Delivered::after(wait), Vec::new()),
            Ok(Delivery::Nothing) | Err(Unanswered::Refused(_)) => Default::default(),
            Err(unanswered) => return Err(unanswered.into()),
        };
        // Beside the messages: a program that shortens nothing delivers them.
        prompt.compact = compact.unwrap_or_default();
        if self.text {
            let shown = Carried {
                whole,
                ..Carried::default()
            };
            if !shown.is_empty() {
                mail.out.print(format_args!("{shown}\n"))?;
            }
        } else {
            return Prompt::print(&prompt, mail);
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Prints the line that the mod reads.
    fn print(prompt: &Delivered, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let line = prompt
            .line()
            .map_err(|e| Refusal::new(format!("the prompt did not serialize: {e}")))?;
        mail.out.print(format_args!("{line}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co msg shortened`.
#[derive(Debug, Args)]
pub struct ShortenedArgs {
    /// The caller's conversation.
    pub conversation: String,
    /// The tokens that it held before.
    #[arg(long)]
    pub before: Option<u64>,
    /// Those that it holds now.
    #[arg(long)]
    pub after: Option<u64>,
    /// Why it was not shortened.
    #[arg(long, value_name = "WHY", conflicts_with_all = ["before", "after"])]
    pub refused: Option<String>,
}

impl ShortenedArgs {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let ShortenedArgs {
            conversation,
            before,
            after,
            refused,
        } = self;
        let done = Shortened {
            conversation,
            before,
            after,
            refused,
        };
        ask::<ShortenedRoute>(mail.daemon, &done, ANSWER)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// How long the daemon may take to print a review. The conversation waits for it between two steps.
const RELAID: Duration = Duration::from_secs(90);

/// `co msg relaid`.
#[derive(Debug, Args)]
pub struct RelaidArgs {
    /// The caller's conversation.
    pub conversation: String,
}

impl RelaidArgs {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let relaid = ask::<RelaidRoute>(mail.daemon, &self.conversation, RELAID)?;
        let line = serde_json::to_string(&relaid).map_err(Refusal::of)?;
        mail.out.print(format_args!("{line}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co msg show`.
#[derive(Debug, Args)]
pub struct Show {
    /// The message, `M-…`.
    pub id: MessageId,
}

impl Show {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let marked = self.print(mail.daemon, mail.home, &mut *mail.out)?;
        mail.note_read(&marked.unwrap_or_default());
        Ok(ExitCode::SUCCESS)
    }

    /// Prints the message to `out` and leaves it unread.
    fn tell(
        &self,
        daemon: &dyn Daemon,
        home: &Home,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let message = ask::<ShowRoute>(daemon, &self.id, ANSWER)?;
        let co = home.co();
        out.print(Shown {
            message: &message,
            co: &co,
        })
    }

    /// Prints the message to `out`, then marks it read: what that marked; none where its reader left, since it
    /// stays unread.
    pub(crate) fn print(
        &self,
        daemon: &dyn Daemon,
        home: &Home,
        out: &mut dyn Output,
    ) -> Result<Option<Vec<MessageId>>, Refusal> {
        self.tell(daemon, home, out)?;
        if out.left() {
            return Ok(None);
        }
        // One the caller sent, or read before, is none of its unread messages, so nothing is marked.
        Ok(Some(ask::<ReadRoute>(daemon, &vec![self.id], ANSWER)?))
    }
}

/// One message as the inbox prints it: its header line, then its text, then for a meeting's message the command
/// that answers its sender.
struct Shown<'a> {
    message: &'a Received,
    /// The member's co command: co is on no member's PATH.
    co: &'a Path,
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = &self.message.message;
        let envelope = &message.envelope;
        writeln!(f, "{}", Header(self.message))?;
        writeln!(f, "{}{}", message.text.trim_end(), Footer(envelope))?;
        if envelope.meeting.is_some() {
            writeln!(
                f,
                "reply to its sender: {} msg send {} --notice --body-file -",
                self.co.display(),
                envelope.name
            )?;
        }
        Ok(())
    }
}

/// `co msg read`.
#[derive(Debug, Args)]
pub struct MarkRead {
    /// The messages, `M-…`.
    #[arg(required = true)]
    pub ids: Vec<MessageId>,
}

impl MarkRead {
    /// How it meets the caller's queue: a read mark resolves no ask, and an open one never holds it.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let marked = ask::<ReadRoute>(mail.daemon, &self.ids, ANSWER)?;
        if !marked.is_empty() {
            let ids: Vec<String> = marked.iter().map(MessageId::to_string).collect();
            mail.out
                .print(format!("marked read: {}\n", ids.join(", ")))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
