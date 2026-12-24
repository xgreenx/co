//! The samples of the program's answers, and whether a page was built for answers that this program still gives.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};

use co_core::IfThere as _;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use thiserror::Error;

/// Where a page keeps its copy of the samples it was built with.
const COPY: &str = "answers";

/// Each table whose keys are data, such as a task's id, by its route and its field: any key fits there, and all values
/// are one place, as the items of a list are.
const KEYED: &[(&str, &str)] = &[("page.day", "titles")];

/// Each route with a sample of its answer, written by `cargo run -p co-web --example samples`.
pub const SAMPLES: &[(&str, &str)] = &[
    ("disk.look", include_str!("../answers/disk.look.json")),
    ("msg.traffic", include_str!("../answers/msg.traffic.json")),
    ("page.day", include_str!("../answers/page.day.json")),
    ("page.deploys", include_str!("../answers/page.deploys.json")),
    ("page.history", include_str!("../answers/page.history.json")),
    ("page.members", include_str!("../answers/page.members.json")),
    ("page.merge_titles", include_str!("../answers/page.merge_titles.json")),
    ("page.merges", include_str!("../answers/page.merges.json")),
    ("page.notes", include_str!("../answers/page.notes.json")),
    ("page.roles", include_str!("../answers/page.roles.json")),
    ("page.rows", include_str!("../answers/page.rows.json")),
    ("page.runs", include_str!("../answers/page.runs.json")),
    ("page.switches", include_str!("../answers/page.switches.json")),
    ("page.talk", include_str!("../answers/page.talk.json")),
    ("page.tasks", include_str!("../answers/page.tasks.json")),
    ("page.waits", include_str!("../answers/page.waits.json")),
    ("page.wishes", include_str!("../answers/page.wishes.json")),
    ("versions.read", include_str!("../answers/versions.read.json")),
];

/// How a page and this program don't fit.
#[derive(Debug, Error)]
pub enum Misfit {
    /// The page's copy did not read.
    #[error("{} does not read: {error}", path.display())]
    Unread {
        /// Which file.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// A file of the copy is no sample.
    #[error("{COPY}/{file} is no sample: {why}")]
    NoSample {
        /// Which.
        file: String,
        /// Why.
        why: String,
    },
    /// The page was built for an answer that this program doesn't have, or has no sample of.
    #[error("the page reads {0}, of which this co has no sample")]
    NoAnswer(String),
    /// The page was built for a field that this program doesn't answer, or answers with another kind of value.
    #[error("the page reads `{field}` of {route}, which this co {instead}")]
    Field {
        /// The answer's route.
        route: String,
        /// The field, by the way to it.
        field: String,
        /// What this program does instead.
        instead: &'static str,
    },
}

/// The kind of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Truth,
    Number,
    Text,
    List,
    Table,
}

/// What values one place of a sample holds: all items of a list are one place. A `null` says nothing.
#[derive(Debug, Default)]
struct Shape {
    kinds: BTreeSet<Kind>,
    /// What a table there holds, by its fields.
    fields: BTreeMap<String, Shape>,
    /// What the items of a list there are.
    items: Option<Box<Shape>>,
}

impl Shape {
    fn one(kind: Kind) -> Shape {
        Shape {
            kinds: BTreeSet::from([kind]),
            ..Shape::default()
        }
    }

    /// Takes in what another value at the same place holds.
    fn merge(&mut self, other: Shape) {
        self.kinds.extend(other.kinds);
        for (name, shape) in other.fields {
            self.fields.entry(name).or_default().merge(shape);
        }
        if let Some(items) = other.items {
            self.items.get_or_insert_default().merge(*items);
        }
    }

    /// The shape of `route`'s answer: each table of [`KEYED`] there holds one kind of item.
    fn of(route: &str, mut whole: Shape) -> Shape {
        for (_, field) in KEYED.iter().filter(|(of, _)| *of == route) {
            if let Some(table) = whole.fields.get_mut(*field) {
                for value in mem::take(&mut table.fields).into_values() {
                    table.items.get_or_insert_default().merge(value);
                }
            }
        }
        whole
    }

    /// The first place `at` or below it where `read` has what this shape hasn't, and what this one does there instead.
    fn lacks(&self, read: &Shape, at: &str) -> Option<(String, &'static str)> {
        // Only `null`, or an empty list: the sample doesn't say what else can stand there.
        if self.kinds.is_empty() {
            return None;
        }
        if !read.kinds.is_subset(&self.kinds) {
            return Some((at.to_owned(), "answers with another kind of value"));
        }
        let fields = read.fields.iter().find_map(|(name, shape)| {
            let at = if at.is_empty() {
                name.clone()
            } else {
                format!("{at}.{name}")
            };
            match self.fields.get(name) {
                Some(own) => own.lacks(shape, &at),
                None => Some((at, "doesn't answer")),
            }
        });
        fields.or_else(|| {
            let (own, items) = self.items.as_ref().zip(read.items.as_ref())?;
            own.lacks(items, &format!("{at}[]"))
        })
    }
}

impl<'de> Deserialize<'de> for Shape {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Shape, D::Error> {
        deserializer.deserialize_any(Reader)
    }
}

/// Reads any value as its shape.
struct Reader;

impl<'de> Visitor<'de> for Reader {
    type Value = Shape;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_unit<E>(self) -> Result<Shape, E> {
        Ok(Shape::default())
    }

    fn visit_bool<E>(self, _: bool) -> Result<Shape, E> {
        Ok(Shape::one(Kind::Truth))
    }

    fn visit_i64<E>(self, _: i64) -> Result<Shape, E> {
        Ok(Shape::one(Kind::Number))
    }

    fn visit_u64<E>(self, _: u64) -> Result<Shape, E> {
        Ok(Shape::one(Kind::Number))
    }

    fn visit_f64<E>(self, _: f64) -> Result<Shape, E> {
        Ok(Shape::one(Kind::Number))
    }

    fn visit_str<E>(self, _: &str) -> Result<Shape, E> {
        Ok(Shape::one(Kind::Text))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Shape, A::Error> {
        let mut items = Box::<Shape>::default();
        while let Some(item) = seq.next_element()? {
            items.merge(item);
        }
        Ok(Shape {
            items: Some(items),
            ..Shape::one(Kind::List)
        })
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Shape, A::Error> {
        let mut shape = Shape::one(Kind::Table);
        while let Some((name, value)) = map.next_entry()? {
            shape.fields.insert(name, value);
        }
        Ok(shape)
    }
}

/// How many answers of the page in `folder` were compared with this program's, every one of which has what the page
/// reads of it: none for a page without a copy of the samples. It compares fields and kinds of values, so a word that
/// this program writes otherwise, such as a state's name, passes.
pub fn compared(folder: &Path) -> Result<usize, Misfit> {
    let copy = folder.join(COPY);
    let unread = |path: &Path| {
        let path = path.to_owned();
        |error| Misfit::Unread { path, error }
    };
    let Some(found) = fs::read_dir(&copy).if_there().map_err(unread(&copy))? else {
        return Ok(0);
    };
    let mut files = Vec::new();
    for file in found {
        files.push(file.map_err(unread(&copy))?.file_name().to_string_lossy().into_owned());
    }
    files.sort();
    for file in &files {
        let why = |why: String| Misfit::NoSample {
            file: file.clone(),
            why,
        };
        let route = file
            .strip_suffix(".json")
            .ok_or_else(|| why("its name doesn't end in .json".to_owned()))?;
        let (_, own) = SAMPLES
            .iter()
            .find(|(name, _)| *name == route)
            .ok_or_else(|| Misfit::NoAnswer(route.to_owned()))?;
        let path = copy.join(file);
        let read = fs::read(&path).map_err(unread(&path))?;
        let read: Shape = serde_json::from_slice(&read).map_err(|e| why(e.to_string()))?;
        let own: Shape = serde_json::from_str(own).map_err(|e| why(e.to_string()))?;
        if let Some((field, instead)) = Shape::of(route, own).lacks(&Shape::of(route, read), "") {
            return Err(Misfit::Field {
                route: route.to_owned(),
                field,
                instead,
            });
        }
    }
    Ok(files.len())
}
