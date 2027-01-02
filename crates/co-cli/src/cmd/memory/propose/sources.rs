//! Where a note's source stands, and whether the words it quotes stand there.

use co_core::{
    DecisionId,
    Refusal,
    daemon::{
        Daemon,
        ask,
    },
};
use co_github::github::GitHub;
use co_ledger::{
    decisions::{
        Ledger,
        Unit,
    },
    notes::{
        Quotation,
        Source,
    },
};
use co_messages::envelope::{
    MessageId,
    ShowRoute,
};

use super::answers::{
    Field,
    Said,
    Wrong,
};
use crate::cmd::msg::ANSWER;

/// The branch a repository serves by default.
const DEFAULT: &str = "HEAD";
/// What to do about a stranger's words.
const CHECK: &str = "check it in the code and name the file";

/// What sources are looked up in.
pub struct Sources<'e> {
    /// The owner's decisions.
    pub decisions: Ledger,
    /// The entries of `docs/decisions.md`.
    pub rulings: Vec<Unit>,
    /// The company's messages.
    pub daemon: &'e dyn Daemon,
    /// The repositories and pull requests.
    pub github: &'e dyn GitHub,
}

/// Why a source could not be told.
pub enum Untold {
    /// It is wrong.
    Wrong(Wrong),
    /// Nobody could look.
    Refused(Refusal),
}

impl From<Wrong> for Untold {
    fn from(wrong: Wrong) -> Untold {
        Untold::Wrong(wrong)
    }
}

impl Sources<'_> {
    /// Whether decision `id`, which `field` names, stands.
    pub fn decision(&self, id: DecisionId, field: Field) -> Result<(), Wrong> {
        if self.decisions.recorded(id).is_none() {
            return Err(field.wrong(format!("there is no decision {id}")));
        }
        match self.decisions.replacing(id).last() {
            Some(newest) => {
                let why = format!(
                    "{} replaced {id}: read it, and cite it if it says so still",
                    newest.id
                );
                Err(field.wrong(why))
            }
            None => Ok(()),
        }
    }

    /// The source `said` names, once `quote` stands there; a decision and a ruling stand by themselves.
    pub fn source(
        &self,
        said: &Said,
        quote: Result<&str, Wrong>,
    ) -> Result<Source, Untold> {
        let source = match said {
            Said::Decision(id) => {
                self.decision(*id, Field::Source)?;
                Source::Decision { id: *id }
            }
            Said::Ruling(id) => {
                let named = |entry: &Unit| {
                    entry.heading.split([' ', '.', ':', ',']).next() == Some(id.as_str())
                };
                if !self.rulings.iter().any(named) {
                    return Err(Field::Source
                        .wrong(format!("docs/decisions.md has no {id}"))
                        .into());
                }
                Source::Ruling { id: id.clone() }
            }
            Said::Message(id) => {
                let quote = quote?;
                let named = id
                    .parse::<MessageId>()
                    .map_err(|error| Field::Source.wrong(error.to_string()))?;
                let message = ask::<ShowRoute>(self.daemon, &named, ANSWER)
                    .map_err(|error| Field::Source.wrong(format!("{id}: {error}")))?;
                self.stands(id, quote, &message.message.text)?;
                Source::Message {
                    id: id.clone(),
                    quote: quote.to_owned(),
                }
            }
            Said::File { repository, path } => {
                let quote = quote?;
                let text = self.github.file_text(repository, path, DEFAULT).map_err(|error| {
                    Untold::Refused(Refusal::new(format!(
                        "{path} in {repository} could not be read, so nothing is kept yet: {error}. A file is named by its owner, \
                         repository and path"
                    )))
                })?;
                let text = text.ok_or_else(|| {
                    Field::Source.wrong(format!(
                        "{repository} has no file {path} on its main branch"
                    ))
                })?;
                self.stands(path, quote, &text)?;
                Source::File {
                    repository: repository.clone(),
                    path: path.clone(),
                    quote: quote.to_owned(),
                }
            }
            Said::Pull(link) if !link.repo.ours() => {
                let why = format!("{} is no repository of ours: {CHECK}", link.repo);
                return Err(Field::Source.wrong(why).into());
            }
            Said::Pull(link) => {
                let quote = quote?;
                let text = self.github.pr_text(link).map_err(|error| {
                    Untold::Refused(Refusal::new(format!(
                        "{link} could not be read, so nothing is kept yet: {error}"
                    )))
                })?;
                let place = link.to_string();
                self.stands(&place, quote, &text.ours).map_err(|absent| {
                    match self.stands(&place, quote, &text.outside) {
                        Ok(()) => Field::Source.wrong(format!(
                            "no owner, member or collaborator of {} wrote these words, nor our App: {CHECK}",
                            link.repo
                        )),
                        Err(_) => absent,
                    }
                })?;
                Source::Pull {
                    link: link.clone(),
                    quote: quote.to_owned(),
                }
            }
            Said::Session => return Err(Field::Quote.absent().into()),
        };
        Ok(source)
    }

    /// The first source the writer's own words `line` name, when it stands: what a note rests on, whose writer quoted
    /// themself.
    pub fn named_in(&self, line: &str) -> Option<Source> {
        line.split(|c: char| c.is_whitespace() || "()[]<>\"'`,;".contains(c))
            .map(|word| word.trim_end_matches(['.', ':']))
            .filter_map(Said::named)
            .find_map(|said| self.source(&said, Ok(line)).ok())
    }

    fn stands(&self, place: &str, quote: &str, text: &str) -> Result<(), Wrong> {
        match Quotation::of(quote).stands_in(text) {
            true => Ok(()),
            false => {
                Err(Field::Quote.wrong(format!("{place} does not hold these words")))
            }
        }
    }
}
