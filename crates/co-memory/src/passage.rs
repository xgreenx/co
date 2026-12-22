//! The passages the search ranks, in the memory graph's search index form: each fact's text with its reason, the names
//! of the entities it is about and the situations it applies in, then each entity's own line.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::fact::FactId;
use crate::fact_store::{Passage, PassageOf};
use crate::rank::SearchError;

/// What a fact's passage is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactParts<'a> {
    /// The fact.
    pub id: FactId,
    /// Its text.
    pub text: &'a str,
    /// Its reason, when it has one.
    pub because: Option<&'a str>,
    /// The names of the entities it is about.
    pub about: &'a [&'a str],
    /// The situations it applies in.
    pub situations: &'a [String],
}

impl From<FactParts<'_>> for Passage {
    /// `text Because: … About: a, b. Applies when: x | y`, each part only when present.
    fn from(fact: FactParts<'_>) -> Passage {
        let mut text = fact.text.to_owned();
        if let Some(because) = fact.because.filter(|because| !because.is_empty()) {
            text.push_str(&format!(" Because: {because}"));
        }
        if !fact.about.is_empty() {
            text.push_str(&format!(" About: {}.", fact.about.join(", ")));
        }
        if !fact.situations.is_empty() {
            text.push_str(&format!(" Applies when: {}", fact.situations.join(" | ")));
        }
        Passage {
            of: PassageOf::Fact(fact.id),
            text,
        }
    }
}

/// A person, repository, tool or term of the graph.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Entity {
    /// Its id in the graph.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// What it is: a person, a repository, a component.
    pub kind: String,
    /// Other names it goes by.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// What it is, in a line.
    #[serde(default)]
    pub note: String,
}

impl From<&Entity> for Passage {
    /// `name (kind; also alias, alias): note`.
    fn from(entity: &Entity) -> Passage {
        let aliases = if entity.aliases.is_empty() {
            "no alias".to_owned()
        } else {
            entity.aliases.join(", ")
        };
        Passage {
            of: PassageOf::Entity(entity.name.clone()),
            text: format!("{} ({}; also {aliases}): {}", entity.name, entity.kind, entity.note),
        }
    }
}

/// A fact as the export holds it, for its passage.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Subject {
    id: FactId,
    text: String,
    #[serde(default)]
    because: Option<String>,
    /// The entities it is about, by id.
    #[serde(default)]
    about: Vec<u32>,
    /// The facts it replaces, each within a scope.
    #[serde(default)]
    replaces: Vec<Replaced>,
    /// `current`, `superseded` or `unknown`; a line without one counts as current.
    #[serde(default)]
    status: Option<String>,
}

impl Subject {
    /// Whether its advice holds: its status is `current` or unnamed.
    fn current(&self) -> bool {
        self.status.as_deref().is_none_or(|status| status == "current")
    }
}

/// A fact another fact replaces, within a scope of `all` or narrower.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Replaced {
    fact: FactId,
}

/// One line of the graph's export.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Line {
    Entity(Entity),
    Fact(Subject),
}

/// One line of the situations file: the situations a fact applies in, and the events they were read from.
#[derive(Deserialize)]
struct Applies {
    id: FactId,
    situations: Vec<String>,
    events: Vec<String>,
}

/// The graph's export with each fact's situations: its facts and entities in the export's order.
#[derive(Clone, Debug, Default)]
pub struct Export {
    facts: Vec<Subject>,
    entities: Vec<Entity>,
    situations: HashMap<FactId, Vec<String>>,
}

impl Export {
    /// The export at `graph` and the situations at `applies`, each a JSONL file.
    pub fn read(graph: &Path, applies: &Path) -> Result<Export, SearchError> {
        let mut export = Export::default();
        let lines = Lines::read(graph)?;
        for (number, line) in &lines {
            match serde_json::from_str::<Line>(line).map_err(|source| SearchError::line(graph, number, source))? {
                Line::Entity(entity) => export.entities.push(entity),
                Line::Fact(fact) => export.facts.push(fact),
            }
        }
        let known = export.facts.iter().map(|fact| fact.id).collect::<HashSet<_>>();
        let lines = Lines::read(applies)?;
        for (number, line) in &lines {
            let x =
                serde_json::from_str::<Applies>(line).map_err(|source| SearchError::line(applies, number, source))?;
            if !known.contains(&x.id) || x.situations.is_empty() || x.events.is_empty() {
                return Err(SearchError::Applies {
                    path: applies.to_owned(),
                    number,
                    fact: x.id,
                });
            }
            export.situations.insert(x.id, x.situations);
        }
        Ok(export)
    }

    /// The facts whose advice no longer holds: those any fact of the export replaces, in any scope, and those whose
    /// status is other than current.
    pub fn stale(&self) -> HashSet<FactId> {
        self.facts
            .iter()
            .flat_map(|fact| fact.replaces.iter().map(|replaced| replaced.fact))
            .chain(self.facts.iter().filter(|fact| !fact.current()).map(|fact| fact.id))
            .collect()
    }

    /// Every passage: the facts that are not stale first, then the entities, each in the export's order, which is the
    /// order the search breaks ties by.
    pub fn passages(&self) -> Vec<Passage> {
        let stale = self.stale();
        let names = self
            .entities
            .iter()
            .map(|entity| (entity.id, entity.name.as_str()))
            .collect::<HashMap<_, _>>();
        let none = Vec::new();
        let facts = self.facts.iter().filter(|fact| !stale.contains(&fact.id)).map(|fact| {
            let about = fact
                .about
                .iter()
                .filter_map(|id| names.get(id).copied())
                .collect::<Vec<_>>();
            Passage::from(FactParts {
                id: fact.id,
                text: &fact.text,
                because: fact.because.as_deref(),
                about: &about,
                situations: self.situations.get(&fact.id).unwrap_or(&none),
            })
        });
        facts.chain(self.entities.iter().map(Passage::from)).collect()
    }
}

/// A JSONL file's lines that hold text, each with its number from 1.
pub(crate) struct Lines(String);

impl From<String> for Lines {
    fn from(text: String) -> Lines {
        Lines(text)
    }
}

impl Lines {
    fn read(path: &Path) -> Result<Lines, SearchError> {
        fs::read_to_string(path)
            .map(Lines)
            .map_err(|source| SearchError::file(path, source))
    }
}

impl<'a> IntoIterator for &'a Lines {
    type Item = (usize, &'a str);
    type IntoIter = Box<dyn Iterator<Item = (usize, &'a str)> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(
            self.0
                .lines()
                .enumerate()
                .filter(|(_, line)| !line.trim().is_empty())
                .map(|(index, line)| (index + 1, line)),
        )
    }
}
