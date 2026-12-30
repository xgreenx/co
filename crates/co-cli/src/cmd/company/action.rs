//! `co action`: which conversations know an action.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    CompanyRoles,
    HookRoom,
    Refusal,
    TaskId,
    daemon::ask,
};
use co_messages::{
    messages::left_open::Owed,
    msg::runs::OwedAtRoute,
    queue::QueueCheck,
};
use co_store::{
    action::{
        Action,
        NamedAction,
    },
    order::Subtask,
    roster::Member,
    store::Store,
};
use co_watch::conversations::{
    ActionRoute,
    Which,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::msg::{
        ANSWER,
        Print,
    },
};

/// Print which conversations know an action, the last one first: where each lies and since when, how long it is, and until
/// when the cache holds it. Without an action, for all that this conversation knows.
#[derive(Debug, Args)]
pub struct ActionArgs {
    /// A row, T-0001/Menu, or a review: the link of its request with the role behind a #,
    /// https://github.com/acme/shop/pull/7#developer; or the key that this command prints.
    action: Option<NamedAction>,
    /// For every action that a conversation was given and that is not over.
    #[arg(long, conflicts_with = "action")]
    all: bool,
}

impl Command for ActionArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let which = match self.action {
            _ if self.all => Which::Open,
            Some(named) => Which::Named(named),
            None => {
                let own = place.conversation(place.reader()?)?;
                Which::Own(own.ok_or_else(|| {
                    Refusal::new(
                        "no conversation runs this command: name an action, or say --all",
                    )
                })?)
            }
        };
        let held = ask::<ActionRoute>(place.daemon()?, &which, ANSWER)?;
        if held.is_empty() {
            ctx.out.print(match which {
                Which::Named(named) => format!("{named}: no conversation knows it\n"),
                Which::Own(_) => "this conversation was given no action\n".to_owned(),
                Which::Open => {
                    "no conversation knows an action that is not over\n".to_owned()
                }
            })?;
        }
        for one in held {
            ctx.out.print(format_args!("{one}\n"))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl Company<'_> {
    /// Writes down that the conversation of the command was given the work on `rows` of `task`, which `member` took: the key of a
    /// row is that of the role which works on it. Nothing for who is no member.
    pub(crate) fn given_rows<'r>(
        &self,
        store: &Store,
        member: Option<&Member>,
        task: &TaskId,
        rows: impl IntoIterator<Item = &'r str>,
    ) {
        let Some(member) = member else {
            return;
        };
        let role = CompanyRoles::position_of(&member.role);
        let work = rows.into_iter().map(|row| {
            let row = Subtask {
                task: task.clone(),
                row: row.to_owned(),
            };
            Action::work(role, row)
        });
        self.given(store, work);
    }

    /// Writes down that the conversation of the command was given `actions`. They are taken by then: a line that is not
    /// written leaves them so, and the next take of the same ones writes it.
    pub(crate) fn given(&self, store: &Store, actions: impl IntoIterator<Item = Action>) {
        let written = || -> Result<(), Refusal> {
            if self.nested()? {
                return Ok(());
            }
            let Some(conversation) = self.conversation(store.reading())? else {
                return Ok(());
            };
            Ok(self.acting(store)?.given_to(&conversation, actions)?)
        };
        if let Err(error) = written() {
            tracing::warn!(%error, "which conversation was given what is taken is not written down");
        }
    }

    /// The asks `owed` at `action` as lines to print.
    pub(crate) fn owes(action: &NamedAction, owed: &[Owed]) -> String {
        if owed.is_empty() {
            return String::new();
        }
        // The oldest that fit, as of the messages that a hook brings.
        let mut room = HookRoom::hook();
        let mut asks = String::new();
        let mut others = Vec::new();
        for one in owed {
            let text = one.to_string();
            match others.is_empty() && room.take(&text) {
                true => asks += &text,
                false => others.push(one.id.to_string()),
            }
        }
        if !others.is_empty() {
            asks += &format!(
                "\nMore wait, and `co msg show <id>` prints each: {}",
                others.join(", ")
            );
        }
        format!(
            "Asks at {action} that were read and not answered. They wait for you now:{asks}\n"
        )
    }

    /// The asks at `action`, which the caller just took, that were read there and not answered, as lines to print. One that
    /// nobody read comes with the next hook.
    pub(crate) fn owed_at(&self, action: &NamedAction) -> Result<String, Refusal> {
        Ok(match ask::<OwedAtRoute>(self.daemon()?, action, ANSWER) {
            Ok(owed) => Company::owes(action, &owed),
            // It is taken, and each stays in its queue.
            Err(why) => format!("Which asks wait at {action} is not known: {why}\n"),
        })
    }
}
