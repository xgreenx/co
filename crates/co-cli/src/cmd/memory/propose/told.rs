//! The lines a member reads without any note: its role's prompt and brief, the company's rules and the lines the
//! triggers say.

use std::{
    collections::BTreeSet,
    fmt,
    io,
    iter,
};

use co_core::{
    Build,
    ConfigError,
    Home,
};
use co_ledger::Guide;
use co_memory::search::Bm25;
use co_roles::roles::{
    Role,
    Templates,
};

use super::NEAREST;
use crate::cmd::hook::triggers::Table;

/// The part of the brief that every member reads, from the build folder.
const FOR_ALL: &str = "templates/brief/common.md";

/// A line some members read without any note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToldLine {
    /// Where it stands, `docs/rules.md:12`, or the trigger that says it.
    pub place: String,
    /// The line.
    pub text: String,
    /// The roles that read it; empty for every role.
    pub roles: Vec<String>,
}

/// A role, as its members' texts go by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reads<'r> {
    /// Its key.
    pub role: &'r str,
    /// Whether `roles.toml` names a brief of its own, which its card holds whole.
    pub briefed: bool,
}

impl<'r> From<&'r Role> for Reads<'r> {
    fn from(role: &'r Role) -> Reads<'r> {
        Reads {
            role: &role.key,
            briefed: !role.brief.is_empty(),
        }
    }
}

/// Every line members read without any note.
#[derive(Clone, Debug, Default)]
pub struct ToldLines(Vec<ToldLine>);

/// The lines nearest to a note, best first.
#[derive(Clone, Debug)]
pub struct Already<'t>(Vec<&'t ToldLine>);

impl FromIterator<ToldLine> for ToldLines {
    fn from_iter<I: IntoIterator<Item = ToldLine>>(lines: I) -> ToldLines {
        ToldLines(lines.into_iter().collect())
    }
}

impl ToldLines {
    /// What `build` tells a member of each of `roles`: its prompt, its brief and the documents that this names, with what
    /// every member reads. A text that is missing tells nothing, and one that does not read is logged too.
    pub fn of<'r>(
        build: &Build,
        roles: impl IntoIterator<Item = Reads<'r>>,
    ) -> ToldLines {
        let templates = Templates::of(build);
        let below = |document: String| format!("../{document}");
        let shared: BTreeSet<String> = iter::once(FOR_ALL.to_owned())
            .chain(templates.documents().into_iter().map(below))
            .collect();
        let own = roles.into_iter().flat_map(|Reads { role, briefed }| {
            let mut texts = vec![format!("../.claude/agents/{role}.md")];
            if !briefed {
                let named = templates.names(&format!("brief/{role}.md"));
                texts.push(format!("templates/brief/{role}.md"));
                texts.extend(named.into_iter().map(below));
            }
            texts.retain(|text| !shared.contains(text));
            texts
                .into_iter()
                .map(|name| (name, vec![role.to_owned()]))
                .collect::<Vec<_>>()
        });
        let own: Vec<_> = own.collect();
        let mut told = ToldLines::default();
        let shared = shared.iter().map(|name| (name.clone(), Vec::new()));
        for (name, roles) in own.into_iter().chain(shared) {
            match build.text(&name) {
                Ok(text) => told.add(&name, &text, &roles),
                Err(ConfigError::Read { source, .. })
                    if source.kind() == io::ErrorKind::NotFound => {}
                Err(error) => tracing::warn!(%error, "a text members read does not read"),
            }
        }
        match Table::of(build) {
            Ok(table) => told.0.extend(table.rules().iter().filter_map(|rule| {
                let say = rule.say.as_ref().filter(|say| say.live)?;
                Some(ToldLine {
                    place: format!("build/triggers.toml, rule {}", rule.name.as_str()),
                    text: say.line.clone(),
                    roles: rule.roles.clone(),
                })
            })),
            Err(error) => tracing::warn!(%error, "the triggers do not read"),
        }
        told
    }

    /// With the lines of the skills in the checkout of `build` and in `home`, which a session loads by itself.
    #[must_use]
    pub fn with_skills(mut self, build: &Build, home: &Home) -> ToldLines {
        let checkout = build.checkout();
        let mut skills = Guide::skills(&checkout, &Home::at(&checkout).claude_skills());
        skills.extend(Guide::skills(home.path(), &home.claude_skills()));
        for Guide { file, text } in skills {
            self.add(&format!("../{file}"), &text, &[]);
        }
        self
    }

    /// Adds each line of `text`, the build folder's file `name`, that says something.
    fn add(&mut self, name: &str, text: &str, roles: &[String]) {
        let place = name
            .strip_prefix("../")
            .map_or_else(|| format!("build/{name}"), str::to_owned);
        let said = text
            .lines()
            .zip(1..)
            .filter(|(line, _)| !line.trim().is_empty());
        self.0.extend(said.map(|(line, number)| ToldLine {
            place: format!("{place}:{number}"),
            text: line.trim().to_owned(),
            roles: roles.to_vec(),
        }));
    }

    /// The nearest to `note` of the lines a member of one of `roles` reads, each text once; with no role, of all.
    pub fn nearest(&self, note: &str, roles: &[String]) -> Already<'_> {
        let mut seen = BTreeSet::new();
        let read = |line: &ToldLine| {
            roles.is_empty()
                || line.roles.is_empty()
                || line.roles.iter().any(|role| roles.contains(role))
        };
        let lines: Vec<&ToldLine> = self
            .0
            .iter()
            .filter(|line| read(line) && seen.insert(line.text.as_str()))
            .collect();
        let best =
            Bm25::of(lines.iter().map(|line| line.text.as_str())).scored(note, NEAREST);
        Already(best.into_iter().map(|(at, _)| lines[at]).collect())
    }
}

impl Already<'_> {
    /// The lines.
    pub fn lines(&self) -> impl Iterator<Item = &ToldLine> {
        self.0.iter().copied()
    }
}

impl fmt::Display for Already<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "Members read these without any note, nearest first. Does one say it already? Then it needs no note:"
        )?;
        self.0
            .iter()
            .try_for_each(|line| writeln!(f, "  {}: {}", line.place, line.text))
    }
}
