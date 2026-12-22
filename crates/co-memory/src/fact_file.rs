//! The fact store in a folder: `graph.jsonl`, the memory graph's JSONL export, to which each added fact is appended
//! as a line of the export's own shape; `applies.jsonl`, the situations each exported fact applies in; and
//! `triggers.jsonl`, the triggers of each exported fact. An added fact's line carries its key and its triggers. A fact
//! another fact's `replaces` names, in any scope, or one whose status is other than current, joins neither the passages
//! nor the triggers, and still reads by id.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use jiff::Zoned;
use serde::{Deserialize, Serialize};

use crate::fact::{Cite, Fact, FactId, FactKind, Facts};
use crate::fact_store::{FactStore, FactStoreError, NewFact, Passage, PassageOf};
use crate::passage::{Entity, Export, FactParts, Lines};
use crate::scope::HeldRoles;

/// The export, in the store's folder.
const GRAPH: &str = "graph.jsonl";
/// The situations file.
const APPLIES: &str = "applies.jsonl";
/// The exported facts' triggers.
const TRIGGERS: &str = "triggers.jsonl";

/// What the store reads of an export line beyond its passage: an entity's names, and a fact with the key it was
/// added under and its triggers.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Line {
    Entity(Entity),
    Fact(Keyed),
}

/// A fact line: the fact, the key it was added under and its triggers.
#[derive(Deserialize)]
struct Keyed {
    #[serde(flatten)]
    fact: Fact,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    triggers: Vec<String>,
}

/// One line of the triggers file.
#[derive(Deserialize)]
struct Triggered {
    id: FactId,
    triggers: Vec<String>,
}

/// An added fact, as the export writes a fact line.
#[derive(Serialize)]
struct Added<'a> {
    r#type: &'static str,
    id: FactId,
    key: &'a str,
    kind: FactKind,
    text: &'a str,
    because: &'a str,
    fixed_by: &'static str,
    at: &'a str,
    status: &'static str,
    decision: &'a str,
    supersedes: [String; 0],
    replaces: [String; 0],
    about: &'a [u32],
    applies_to: [String; 0],
    cites: &'a [Cite],
    triggers: &'a [String],
}

/// The fact store in a folder.
pub struct FactFile {
    folder: PathBuf,
    facts: BTreeMap<FactId, Fact>,
    passages: Vec<Passage>,
    /// How many of `passages` are facts': they come first, then the entities'.
    fact_passages: usize,
    triggers: Vec<Passage>,
    keys: HashMap<String, FactId>,
    /// Each entity's id by its name and by each alias, lowercase.
    entities: HashMap<String, u32>,
    /// Each entity's name by its id.
    names: HashMap<u32, String>,
    next: FactId,
    /// The export's length in bytes when last read.
    length: u64,
}

impl FactFile {
    /// The folder a store's path names: the path itself, or the folder a link to it names now.
    pub fn folder(path: &Path) -> Result<PathBuf, FactStoreError> {
        path.canonicalize().map_err(|source| FactStoreError::File {
            path: path.to_owned(),
            source,
        })
    }

    /// The store in `folder`.
    pub fn open(folder: &Path) -> Result<FactFile, FactStoreError> {
        let graph = folder.join(GRAPH);
        let export = fs::read(&graph).map_err(|source| FactStoreError::File {
            path: graph.clone(),
            source,
        })?;
        let read = Export::read(&graph, &folder.join(APPLIES))?;
        let passages = read.passages();
        let fact_passages = passages
            .iter()
            .take_while(|passage| matches!(passage.of, PassageOf::Fact(_)))
            .count();
        let mut store = FactFile {
            folder: folder.to_owned(),
            facts: BTreeMap::new(),
            passages,
            fact_passages,
            triggers: Vec::new(),
            keys: HashMap::new(),
            entities: HashMap::new(),
            names: HashMap::new(),
            next: FactId(1),
            length: export.len() as u64,
        };
        let triggers = folder.join(TRIGGERS);
        match fs::read_to_string(&triggers) {
            Ok(text) => {
                for (number, line) in &Lines::from(text) {
                    let triggered = serde_json::from_str::<Triggered>(line).map_err(|source| FactStoreError::Line {
                        path: triggers.clone(),
                        number,
                        source,
                    })?;
                    store.push_triggers(triggered.id, &triggered.triggers);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(FactStoreError::File { path: triggers, source }),
        }
        let export = String::from_utf8(export).map_err(|error| FactStoreError::File {
            path: graph.clone(),
            source: io::Error::other(error),
        })?;
        for (number, line) in &Lines::from(export) {
            let line = serde_json::from_str::<Line>(line).map_err(|source| FactStoreError::Line {
                path: graph.clone(),
                number,
                source,
            })?;
            store.take(line);
        }
        let stale = read.stale();
        store
            .triggers
            .retain(|trigger| !matches!(&trigger.of, PassageOf::Fact(id) if stale.contains(id)));
        Ok(store)
    }

    /// Takes in one export line: an entity's names, or a fact with its key and triggers.
    fn take(&mut self, line: Line) {
        match line {
            Line::Entity(entity) => {
                for name in entity.aliases.iter().chain([&entity.name]) {
                    self.entities.entry(name.to_lowercase()).or_insert(entity.id);
                }
                self.names.insert(entity.id, entity.name);
            }
            Line::Fact(keyed) => {
                let id = keyed.fact.id;
                self.next = self.next.max(FactId(id.0 + 1));
                self.push_triggers(id, &keyed.triggers);
                if let Some(key) = keyed.key {
                    self.keys.insert(key, id);
                }
                self.facts.insert(id, keyed.fact);
            }
        }
    }

    /// The passages a session holding `held` searches: every entity's, and each fact's whose scope shows it.
    pub fn passages_for(&self, held: &HeldRoles) -> Vec<Passage> {
        self.passages
            .iter()
            .filter(|passage| match &passage.of {
                PassageOf::Fact(id) => self.facts.get(id).is_some_and(|fact| fact.scope.shows(held)),
                PassageOf::Entity(_) => true,
            })
            .cloned()
            .collect()
    }

    fn push_triggers(&mut self, fact: FactId, triggers: &[String]) {
        self.triggers.extend(triggers.iter().map(|text| Passage {
            of: PassageOf::Fact(fact),
            text: text.clone(),
        }));
    }

    /// Whether the export grew since this store read it: another writer added to it.
    fn moved(&self, export: &mut File) -> io::Result<bool> {
        Ok(export.seek(SeekFrom::End(0))? != self.length)
    }

    /// Appends `fact` under the next id to `export`, which this writer holds locked, and takes it in.
    fn append(&mut self, export: &mut File, fact: &NewFact) -> Result<FactId, FactStoreError> {
        let id = self.next;
        let about: Vec<u32> = fact
            .about
            .iter()
            .filter_map(|name| self.entities.get(&name.to_lowercase()).copied())
            .collect();
        let at = Zoned::now().date().to_string();
        let mut line = serde_json::to_vec(&Added {
            r#type: "fact",
            id,
            key: &fact.key,
            kind: fact.kind,
            text: &fact.text,
            because: fact.because.as_deref().unwrap_or_default(),
            fixed_by: "",
            at: &at,
            status: "current",
            decision: fact.decision.as_deref().unwrap_or_default(),
            supersedes: [],
            replaces: [],
            about: &about,
            applies_to: [],
            cites: &fact.cites,
            triggers: &fact.triggers,
        })?;
        line.push(b'\n');
        export.write_all(&line)?;
        self.length += line.len() as u64;
        let names: Vec<&str> = about
            .iter()
            .filter_map(|id| self.names.get(id).map(String::as_str))
            .collect();
        let passage = Passage::from(FactParts {
            id,
            text: &fact.text,
            because: fact.because.as_deref(),
            about: &names,
            situations: &[],
        });
        self.passages.insert(self.fact_passages, passage);
        self.fact_passages += 1;
        self.take(serde_json::from_slice::<Line>(&line)?);
        Ok(id)
    }
}

impl Facts for FactFile {
    fn fact(&self, id: FactId) -> Option<&Fact> {
        self.facts.get(&id)
    }

    fn all(&self) -> Vec<&Fact> {
        self.facts.values().collect()
    }
}

impl FactStore for FactFile {
    fn passages(&self) -> &[Passage] {
        &self.passages
    }

    fn triggers(&self) -> &[Passage] {
        &self.triggers
    }

    /// Under the export's lock: reads the store again only when another writer added to it since, returns the fact a
    /// stored key names, else appends the fact's line.
    fn add(&mut self, fact: NewFact) -> Result<Fact, FactStoreError> {
        let mut export = OpenOptions::new()
            .read(true)
            .append(true)
            .open(self.folder.join(GRAPH))?;
        export.lock()?;
        if self.moved(&mut export)? {
            *self = FactFile::open(&self.folder)?;
        }
        let id = match self.keys.get(&fact.key) {
            Some(&id) => id,
            None => self.append(&mut export, &fact)?,
        };
        drop(export);
        self.facts
            .get(&id)
            .cloned()
            .ok_or_else(|| io::Error::other(format!("{id} is no fact of the store after its add")).into())
    }
}
