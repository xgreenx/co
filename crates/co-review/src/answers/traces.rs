//! The traces of a change: how a person or a program comes to a function that it changed. A reviewer is asked about each.

use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    fmt,
    ops::Range,
};

use co_callers::{
    Entries,
    Reaches,
};
use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use super::{
    AnswerRow,
    Answerer,
    Grounds,
    RowBody,
};
use crate::{
    form::Asks,
    outside::CallKind,
};

/// How many bytes the mark of a function's code has.
const MARK: usize = 8;

/// What a trace is known by at a later head.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct TraceId {
    /// What the entry point is.
    of: CallKind,
    /// Its name.
    entry: String,
    /// Its file.
    file: String,
    /// The changed function.
    changed: String,
}

/// A trace as a reviewer was asked about it at one head.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Trace {
    #[serde(flatten)]
    pub(crate) id: TraceId,
    /// The entry point's line.
    line: u32,
    /// Each caller from the changed function up to the entry point, that one last.
    through: Vec<Caller>,
}

/// A caller on a trace.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Caller {
    name: String,
    /// Where it calls the one before it, as `file:line`.
    at: String,
    /// The call goes through a trait or a closure, so that another code may be meant.
    #[serde(default, skip_serializing_if = "is_sure")]
    unsure: bool,
}

/// Whether a caller is left without the word that it is unsure.
fn is_sure(unsure: &bool) -> bool {
    !unsure
}

impl Trace {
    fn of(trace: &co_callers::Trace<'_>) -> Trace {
        let co_callers::Trace { to, way } = trace;
        let callers = way.through.iter().map(|step| Caller {
            name: step.name.clone(),
            at: step.at.to_string(),
            unsure: step.unsure,
        });
        Trace {
            id: TraceId {
                of: CallKind::entry(way.entry.kind),
                entry: way.entry.name.clone(),
                file: way.entry.at.file.clone(),
                changed: to.name.clone(),
            },
            line: way.entry.at.line,
            through: callers.collect(),
        }
    }

    /// The question `text` about it, with its own names where `text` holds `{entry}` and `{changed}`.
    pub(crate) fn asked(&self, text: &str) -> String {
        let TraceId { entry, changed, .. } = &self.id;
        text.trim()
            .replace("{entry}", entry)
            .replace("{changed}", changed)
    }

    /// It and the question `text` about it on one line, which tells it from another trace of its number.
    pub(crate) fn words(&self, text: &str) -> String {
        Asks::words(self, &self.asked(text))
    }
}

impl fmt::Display for Trace {
    /// Its entry point on the first line, then the changed function and each caller above it, a line each.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TraceId {
            of,
            entry,
            file,
            changed,
        } = &self.id;
        writeln!(f, "{of} `{entry}` at {file}:{}", self.line)?;
        writeln!(f, "   `{changed}`, changed")?;
        for Caller { name, at, unsure } in &self.through {
            let unsure = if *unsure { ", unsure" } else { "" };
            writeln!(f, "   ← `{name}` at {at}{unsure}")?;
        }
        Ok(())
    }
}

/// A changed function and how many entry points it reaches.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Reached {
    pub(crate) name: String,
    pub(crate) entries: usize,
}

impl Reached {
    /// Those of a change, the fewest entry points first; one that reaches none is left out.
    pub(crate) fn all(reaches: &Reaches) -> Vec<Reached> {
        let reaching = reaches
            .changed
            .iter()
            .filter(|changed| !changed.ways.is_empty());
        let mut all: Vec<Reached> = reaching
            .map(|changed| Reached {
                name: changed.name.clone(),
                entries: changed.ways.len(),
            })
            .collect();
        all.sort_by_key(|reached| reached.entries);
        all
    }
}

/// What following a change gives one reviewer to be asked.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Traced {
    /// The traces put to it. A trace's number is its order here, from 1.
    pub(crate) traces: Vec<Trace>,
    /// How many more there are, past the settings' number.
    #[serde(default)]
    pub(crate) past: usize,
    /// The functions whose traces are not shown, since they reach too many entry points.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) wide: Vec<Reached>,
    /// Why a trace may be missing, a sentence each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) lacks: Vec<String>,
    /// Every changed function that a trace starts from at this head, with a mark of its code.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    from: BTreeMap<String, String>,
}

/// Where a changed function stands at the head.
pub(crate) struct Start {
    name: String,
    pub(crate) file: String,
    lines: Range<u32>,
}

impl Start {
    /// The code of it in `text`, that of its file, without comments, empty lines and indents.
    fn code<'t>(&self, text: &'t str) -> impl Iterator<Item = &'t str> {
        let first = self.lines.start.saturating_sub(1) as usize;
        let lines = text
            .lines()
            .skip(first)
            .take(self.lines.len())
            .map(str::trim);
        lines.filter(|line| !line.is_empty() && !line.starts_with("//"))
    }
}

impl Traced {
    /// The traces with a caller to the functions `stricter`, whose rule or answer changed; where none is named, to each
    /// that few entry points reach.
    pub(crate) fn all(reaches: &Reaches, stricter: &[String]) -> Traced {
        let Entries {
            of,
            wide,
            elsewhere: _,
        } = reaches.entries(stricter);
        // An entry point that is itself what changed has no caller that hands it something.
        let called = of
            .iter()
            .flat_map(|one| &one.traces)
            .filter(|one| !one.way.through.is_empty());
        let mut traces: Vec<&co_callers::Trace<'_>> = called.collect();
        traces.sort_by_key(|one| one.order());
        let traces: Vec<Trace> = traces.into_iter().map(Trace::of).collect();
        let from = traces
            .iter()
            .map(|one| (one.id.changed.clone(), String::new()));
        let wide = wide.into_iter().map(|(changed, entries)| Reached {
            name: changed.name.clone(),
            entries,
        });
        Traced {
            past: 0,
            lacks: reaches.lacks(),
            wide: wide.collect(),
            from: from.collect(),
            traces,
        }
    }

    /// Where each function that a trace starts from stands, by what `reaches` tells of it.
    pub(crate) fn starts(&self, reaches: &Reaches) -> Vec<Start> {
        let changed = reaches
            .changed
            .iter()
            .filter(|one| self.from.contains_key(&one.name));
        let starts = changed.map(|one| Start {
            name: one.name.clone(),
            file: one.at.file.clone(),
            lines: one.body.clone(),
        });
        starts.collect()
    }

    /// The same, each function marked by its code: `starts` tells where it stands and `text` the text of a file.
    pub(crate) fn marked<'t>(
        mut self,
        starts: &[Start],
        text: impl Fn(&str) -> Option<&'t str>,
    ) -> Traced {
        // Two functions of one name have one mark.
        let mut code: BTreeMap<&str, Sha256> = BTreeMap::new();
        for start in starts {
            let own = code.entry(&start.name).or_default();
            for line in text(&start.file)
                .into_iter()
                .flat_map(|text| start.code(text))
            {
                own.update(line);
                own.update("\n");
            }
        }
        for (name, code) in code {
            self.from
                .insert(name.to_owned(), hex::encode(&code.finalize()[..MARK]));
        }
        self
    }

    /// The number that the trace `number` had in `earlier`, where its way and the code of its changed function are the same
    /// there. What stands at the lines of its callers is not known here.
    pub(crate) fn before(&self, number: usize, earlier: &Traced) -> Option<usize> {
        let one = self.traces.get(number.checked_sub(1)?)?;
        let changed = &one.id.changed;
        let mark = self.from.get(changed).filter(|mark| !mark.is_empty())?;
        let is_same = earlier.from.get(changed) == Some(mark);
        let at = earlier.traces.iter().position(|then| then == one)?;
        is_same.then_some(at + 1)
    }

    /// The traces alone, without the word on what is not shown.
    pub(crate) fn alone(&self) -> Traced {
        Traced {
            traces: self.traces.clone(),
            ..Traced::default()
        }
    }

    /// Leaves at most `most` for the reviewer `who`, by the lines `rows` of the pull request: those that no other
    /// reviewer has at this head come first. One that answered at an earlier head is asked again only what it left open,
    /// and what starts from a function whose code no head before had.
    pub(crate) fn pick(
        mut self,
        rows: &[AnswerRow],
        who: Answerer<'_>,
        sha: &Sha,
        most: usize,
    ) -> Traced {
        let put = rows.iter().filter_map(|row| match &row.body {
            RowBody::TracesPut { traced, .. } => Some((row, traced)),
            _ => None,
        });
        let (here, before): (Vec<_>, Vec<_>) = put.partition(|(row, _)| row.sha == *sha);
        let answered = TraceAnswered::of(rows, who);
        if !answered.is_empty() {
            let known: HashSet<(&String, &String)> =
                before.iter().flat_map(|(_, traced)| &traced.from).collect();
            let mine = before.iter().filter(|(row, _)| row.session == who.session);
            let mine: HashSet<&TraceId> = mine
                .flat_map(|(_, traced)| &traced.traces)
                .map(|one| &one.id)
                .collect();
            self.traces.retain(|one| {
                let open = mine.contains(&one.id) && !answered.contains_key(&one.id);
                let mark = self.from.get_key_value(&one.id.changed);
                open || mark.is_none_or(|mark| !known.contains(&mark))
            });
        }
        let others = here.iter().filter(|(row, _)| row.session != who.session);
        let others: HashSet<&TraceId> = others
            .flat_map(|(_, traced)| &traced.traces)
            .map(|one| &one.id)
            .collect();
        self.traces.sort_by_key(|one| others.contains(&one.id));
        self.past = self.traces.len().saturating_sub(most);
        self.traces.truncate(most);
        self
    }
}

/// A reviewer's answer about one trace.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct TraceAnswered {
    pub(crate) trace: TraceId,
    #[serde(flatten)]
    pub(crate) grounds: Grounds,
    /// The number of the review's finding it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finding: Option<usize>,
}

impl TraceAnswered {
    /// What `who` answered in `rows`, the newest answer about each trace.
    pub(crate) fn of<'r>(
        rows: &'r [AnswerRow],
        who: Answerer<'_>,
    ) -> HashMap<&'r TraceId, &'r TraceAnswered> {
        let mine = rows.iter().filter(|row| who.wrote(row));
        let answers = mine.filter_map(|row| match &row.body {
            RowBody::TracesAnswered { answers, .. } => Some(answers),
            _ => None,
        });
        answers
            .flatten()
            .map(|answer| (&answer.trace, answer))
            .collect()
    }
}
