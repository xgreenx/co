//! The lines that the rules of `triggers.toml` say at the rows of a take that its member typed: a take that the daemon lays brings
//! them by itself.

use co_core::Refusal;
use co_store::{
    Row,
    roster::Member,
    task::Task,
};

use crate::{
    Company,
    Output,
    cmd::{
        hook::{
            lines::Lines,
            post::Conversation,
            triggers::{
                Said,
                Table,
            },
        },
        msg::Print as _,
    },
};

/// What one conversation reads of them: the line of each rule, or the text of one with a `file`.
#[derive(Default)]
pub(crate) struct RowLines {
    /// Each rule with what it says.
    said: Vec<(String, String)>,
    /// Where it is written down that they were told; none outside of a conversation.
    told: Option<(Lines, Conversation)>,
}

impl RowLines {
    /// Those at `rows` of `task`, which `member` took, that the conversation of `place` does not hold. None where the rules do not
    /// read: the rows are taken all the same.
    pub(crate) fn of<'r>(
        place: &Company<'_>,
        task: &Task,
        (member, rows): (Option<&Member>, impl Iterator<Item = &'r Row>),
    ) -> RowLines {
        let told = place.home().ok().map(Lines::of);
        let Some((lines, conversation)) = told.zip(Conversation::of_env(place.env()))
        else {
            return RowLines::default();
        };
        let table = match Table::of(place.build()) {
            Ok(table) => table.for_role(member.map(|member| member.role.as_str())),
            Err(error) => {
                tracing::warn!(%error, "the rules at a row do not read");
                return RowLines::default();
            }
        };
        let said: Vec<Said<'_>> = rows
            .flat_map(|row| table.said_at_row(row, &task.repos))
            .collect();
        let told = lines
            .untold(&conversation, said.iter().cloned())
            .into_iter();
        let told = told.map(|said| (said.rule.to_owned(), said.line.to_owned()));
        let texts = lines.files(&conversation, said).into_iter();
        let texts = texts.map(|read| (read.rule, read.call.printed));
        RowLines {
            said: told.chain(texts).collect(),
            told: Some((lines, conversation)),
        }
    }

    pub(crate) fn print(&self, out: &mut dyn Output) -> Result<(), Refusal> {
        for (_, line) in &self.said {
            out.print(format_args!("\n{}\n", line.trim_end()))?;
        }
        Ok(())
    }

    /// Writes down that the conversation holds them.
    pub(crate) fn are_told(&self) {
        let Some((lines, conversation)) = &self.told else {
            return;
        };
        for (rule, _) in &self.said {
            if let Err(error) = lines.mark(conversation, rule) {
                tracing::warn!(%error, "a rule's mark did not write: the conversation reads its line again");
            }
        }
    }
}
