//! `build/roles.toml` and the positions table of `docs/org.md`, checked against each other at load.

use std::{
    path::Path,
    sync::LazyLock,
};

use co_core::{
    Build,
    CompanyRoles,
    ConfigError,
    Effort,
    Globs,
    REVIEWER,
    Refuses,
    Sha,
    pattern,
};
use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize;
use thiserror::Error;

use super::compose::AGENTS;

/// The names that Claude Code has for a model beside its id; `inherit` is the one of the session that starts it.
const SHORT: [&str; 5] = ["opus", "sonnet", "haiku", "fable", "inherit"];
/// A model's name as a provider writes it, with the size of its window at the end where it is not the usual one.
static MODEL: LazyLock<Regex> = pattern!(r"^[A-Za-z0-9][A-Za-z0-9._:/@-]*(?:\[1m\])?$");

/// `| **Team lead** (one per feature) | `feature-lead` | manager | 3 discovery, … | merges for its feature; … |`
static ROW: LazyLock<Regex> = pattern!(
    r"^\|\s*\*\*(?P<name>[^*]+)\*\*[^|]*\|(?P<cards>[^|]*)\|(?P<reports>[^|]*)\|(?P<steps>[^|]*)\|(?P<approves>[^|]*)\|\s*$"
);
static CARD: LazyLock<Regex> = pattern!(r"`([a-z-]+)`");
/// "8 review of important parts" among a position's flow steps.
static REVIEW_STEP: LazyLock<Regex> = pattern!(r"(?:^|,\s*)8\b");

/// Why the catalog cannot load, or a role cannot be found in it.
#[derive(Debug, Error)]
pub enum CatalogError {
    /// A build file that cannot be read or does not parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// `roles.toml` and `docs/org.md` disagree, or a value breaks a rule.
    #[error("{0}")]
    Invalid(String),
}

impl Refuses for CatalogError {}

/// A section of a personality file a session reads at start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Section {
    /// The file, relative to the personality repository.
    pub file: String,
    /// The section's heading line.
    pub heading: String,
}

/// The commit of a repository that the texts of the company's cards are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The repository, `owner/repo`.
    pub repo: String,
    /// The full commit.
    pub commit: Sha,
}

/// The texts the company's cards are built from: which, and where they stand.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawTexts")]
pub struct Texts {
    /// Where they are pinned; none where they are the company repository's own.
    pub pin: Option<Pin>,
    /// The paths exported, each a file, a folder or a glob.
    pub paths: Vec<String>,
    /// The sections every session reads at start.
    pub start: Vec<Section>,
}

/// `[personality]` as written.
#[derive(Deserialize)]
struct RawTexts {
    repo: Option<String>,
    commit: Option<Sha>,
    paths: Vec<String>,
    start: Vec<Section>,
}

/// Why a `[personality]` names no texts.
#[derive(Clone, Copy, Debug, Error)]
#[error(
    "[personality] names both `repo` and `commit`, or neither for the texts of this repository"
)]
struct HalfAPin;

impl Texts {
    /// That the repository's own texts are none of its prompts: the name of the texts stands in each prompt, so it would
    /// change with every prompt that is made.
    fn name_no_prompt<'r>(
        &self,
        mut roles: impl Iterator<Item = &'r String>,
    ) -> Result<(), CatalogError> {
        let prompt = match self.pin {
            Some(_) => None,
            None => {
                let paths = Paths::of(&self.paths).map_err(|e| {
                    CatalogError::Invalid(format!("a path of [personality]: {e}"))
                })?;
                roles.find_map(|role| {
                    let prompt = format!("{AGENTS}/{role}.md");
                    paths.hold(&prompt).then_some(prompt)
                })
            }
        };
        match prompt {
            None => Ok(()),
            Some(prompt) => Err(CatalogError::Invalid(format!(
                "`paths` of [personality] take in {prompt}, a prompt that is made from them: name the texts' own folders"
            ))),
        }
    }
}

/// The paths of [`Texts`], as a file is looked for in them: a glob matches a whole path, its `*` within one folder.
#[derive(Clone, Debug)]
pub(crate) struct Paths {
    globs: Globs,
    /// Those that are no glob: each a file or a folder.
    plain: Vec<String>,
}

impl Paths {
    /// Those of `written`; the first glob that is none is the error.
    pub(crate) fn of(written: &[String]) -> Result<Paths, globset::Error> {
        let (globs, plain) = written.iter().cloned().partition(|p| p.contains('*'));
        Ok(Paths {
            globs: Globs::new(globs)?,
            plain,
        })
    }

    /// Whether they hold `path`: a glob that matches it whole, or a path it is or lies under.
    pub(crate) fn hold(&self, path: &str) -> bool {
        self.globs.holds(path)
            || self.plain.iter().any(|p| {
                path == p
                    || path
                        .strip_prefix(p.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            })
    }
}

impl TryFrom<RawTexts> for Texts {
    type Error = HalfAPin;

    fn try_from(raw: RawTexts) -> Result<Texts, HalfAPin> {
        let pin = match (raw.repo, raw.commit) {
            (Some(repo), Some(commit)) => Some(Pin { repo, commit }),
            (None, None) => None,
            _ => return Err(HalfAPin),
        };
        Ok(Texts {
            pin,
            paths: raw.paths,
            start: raw.start,
        })
    }
}

/// One row of the positions table in `docs/org.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    /// The position, as the row bolds it.
    pub name: String,
    /// The cards the row names, in its order.
    pub cards: Vec<String>,
    /// The card cell as written.
    pub cards_text: String,
    /// Whom the position reports to.
    pub reports_to: String,
    /// The flow steps it works in.
    pub steps: String,
    /// What it approves.
    pub approves: String,
}

impl Position {
    /// The positions of `org`'s table that name a card, by name, in table order.
    pub fn table(org: &str) -> IndexMap<String, Position> {
        let mut found = IndexMap::new();
        for row in org.lines().filter_map(|line| ROW.captures(line)) {
            let cards: Vec<String> = CARD
                .captures_iter(&row["cards"])
                .map(|c| c[1].to_owned())
                .collect();
            if cards.is_empty() {
                continue;
            }
            let name = row["name"].trim().to_owned();
            let position = Position {
                name: name.clone(),
                cards,
                cards_text: row["cards"].trim().to_owned(),
                reports_to: row["reports"].trim().to_owned(),
                steps: row["steps"].trim().to_owned(),
                approves: row["approves"].trim().to_owned(),
            };
            found.insert(name, position);
        }
        found
    }
}

/// A file a role opens, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// When to open it.
    pub when: String,
    /// What to open.
    pub what: String,
}

impl Read {
    /// Each `[when, what]` row, or why one has another shape.
    fn rows(rows: Vec<Vec<String>>) -> Result<Vec<Read>, CatalogError> {
        let bad: Vec<&Vec<String>> = rows.iter().filter(|row| row.len() != 2).collect();
        if !bad.is_empty() {
            return Err(CatalogError::Invalid(format!(
                "each read row is [when, what]: {bad:?}"
            )));
        }
        let pairs = rows
            .into_iter()
            .filter_map(|row| <[String; 2]>::try_from(row).ok());
        Ok(pairs.map(|[when, what]| Read { when, what }).collect())
    }
}

/// A role of the company: its position, the card it runs and the session it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// Its key in `roles.toml`.
    pub key: String,
    /// Its title, its position's name unless it names one.
    pub title: String,
    /// Its row of `docs/org.md`.
    pub position: Position,
    /// Its personality card, or its brief's name.
    pub card: String,
    /// The model it runs on.
    pub model: String,
    /// The tools it may use.
    pub tools: Vec<String>,
    /// What it is for, as the agent listing shows it.
    pub description: String,
    /// The files it opens, and when.
    pub read: Vec<Read>,
    /// A bullet of the company context only this role reads: what its layer does and hands down.
    pub layer: String,
    /// The company's own text of the role, in place of the owner's core and card: `card` then only names his file.
    pub text: String,
    /// The company's files that its prompt carries behind that, by their paths from the checkout: what this role uses and not
    /// every one.
    pub carries: Vec<String>,
    /// A company brief in place of a personality card: the role is no copy of the
    /// owner, and `card` is the brief's name.
    pub brief: String,
}

impl Role {
    /// The id of its model; none where Claude Code picks one by a short name.
    pub fn model_id(&self) -> Option<&str> {
        let model = self.model.as_str();
        let name = model.strip_suffix("[1m]").unwrap_or(model);
        (!SHORT.contains(&name)).then_some(model)
    }

    /// Whether it may review a PR: its position works in flow step 8, and this is the card it reviews with. A
    /// position with two cards reviews with the second: "`developer`, and `reviewer` when reviewing a peer".
    fn reviews(&self) -> bool {
        let cards = &self.position.cards;
        REVIEW_STEP.is_match(&self.position.steps)
            && (cards.len() == 1 || cards.first() != Some(&self.card))
    }
}

/// `roles.toml` as written.
#[derive(Deserialize)]
struct RawCatalog {
    personality: Texts,
    common: RawCommon,
    role: IndexMap<String, RawRole>,
}

/// What every role shares.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCommon {
    read: Vec<Vec<String>>,
    #[serde(rename = "compact_at")]
    _compact_at: Option<u64>,
    #[serde(rename = "review_compact_at")]
    _review_compact_at: Option<u64>,
}

/// One role as written. A key it does not name is refused: a misspelt setting would leave the role at its default.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRole {
    title: Option<String>,
    card: Option<String>,
    brief: Option<String>,
    model: String,
    tools: Vec<String>,
    description: String,
    #[serde(default)]
    read: Vec<Vec<String>>,
    #[serde(default)]
    layer: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    carries: Vec<String>,
    // Read here for their types alone; `co_core::Build` gives them to those who use them.
    #[serde(rename = "called")]
    _called: Option<String>,
    #[serde(rename = "every")]
    _every: Option<String>,
    #[serde(rename = "effort")]
    _effort: Option<Effort>,
    #[serde(rename = "user_servers")]
    _user_servers: Option<bool>,
    #[serde(rename = "records")]
    _records: Option<bool>,
    #[serde(rename = "compact_at")]
    _compact_at: Option<u64>,
}

impl RawRole {
    /// The role `key` as written, at the one row of `positions` that holds its card; or why it is none.
    fn role(
        self,
        key: String,
        positions: &IndexMap<String, Position>,
    ) -> Result<Role, CatalogError> {
        let card = match (&self.card, &self.brief) {
            (Some(card), None) => card.clone(),
            (None, Some(brief)) => Path::new(brief)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            _ => {
                return Err(CatalogError::Invalid(format!(
                    "role {key}: give it a personality `card` or a company `brief`, not both or neither"
                )));
            }
        };
        let rows: Vec<&Position> = positions
            .values()
            .filter(|p| p.cards.contains(&card))
            .collect();
        let [position] = rows.as_slice() else {
            return Err(CatalogError::Invalid(format!(
                "role {key}: card {card:?} is in {} rows of docs/org.md, not one",
                rows.len()
            )));
        };
        if !MODEL.is_match(&self.model) {
            return Err(CatalogError::Invalid(format!(
                "role {key}: {:?} is no model's name: letters, digits and `.-_:/@`, the first one a letter or a digit, and \
                 `[1m]` at the end or nothing",
                self.model
            )));
        }
        Ok(Role {
            key,
            title: self.title.unwrap_or_else(|| position.name.clone()),
            position: (*position).clone(),
            card,
            model: self.model,
            tools: self.tools,
            description: self.description,
            read: Read::rows(self.read)?,
            layer: self.layer,
            text: self.text,
            carries: self.carries,
            brief: self.brief.unwrap_or_default(),
        })
    }
}

/// Every role, its card's position in `docs/org.md`, and the texts of the cards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    /// The texts the cards come from.
    pub texts: Texts,
    /// The files every role opens, and when.
    pub common_read: Vec<Read>,
    /// Each role by key, in `roles.toml`'s order.
    pub roles: IndexMap<String, Role>,
}

impl Catalog {
    /// The catalog of `build`, or why its `roles.toml` and `docs/org.md` disagree.
    pub fn load(build: &Build) -> Result<Catalog, CatalogError> {
        Catalog::of(&build.text(Build::ROLES)?, &build.text(Build::ORG)?)
    }

    /// The catalog of `roles`, a `roles.toml`, and `org`, a `docs/org.md`, or why they disagree.
    pub(crate) fn of(roles: &str, org: &str) -> Result<Catalog, CatalogError> {
        let raw: RawCatalog = Build::parse(Build::ROLES, roles)?;
        let positions = Position::table(org);
        raw.personality.name_no_prompt(raw.role.keys())?;
        Ok(Catalog {
            texts: raw.personality,
            common_read: Read::rows(raw.common.read)?,
            roles: Catalog::roles(raw.role, &positions)?,
        })
    }

    fn roles(
        raw: IndexMap<String, RawRole>,
        positions: &IndexMap<String, Position>,
    ) -> Result<IndexMap<String, Role>, CatalogError> {
        let mut roles = IndexMap::new();
        for (key, r) in raw {
            roles.insert(key.clone(), r.role(key, positions)?);
        }
        let covered: Vec<&str> = roles.values().map(|r| r.card.as_str()).collect();
        let missing: Vec<String> = positions
            .values()
            .flat_map(|p| p.cards.iter().map(move |c| (p, c)))
            .filter(|(_, card)| !covered.contains(&card.as_str()))
            .map(|(p, card)| format!("{}: {card}", p.name))
            .collect();
        if !missing.is_empty() {
            return Err(CatalogError::Invalid(format!(
                "docs/org.md cards without a role in build/roles.toml: {}",
                missing.join(", ")
            )));
        }
        let mut unique = covered.clone();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() < roles.len() {
            return Err(CatalogError::Invalid(
                "two roles in build/roles.toml share one card".to_owned(),
            ));
        }
        Ok(roles)
    }

    /// The role `key`, or why there is none.
    pub fn role(&self, key: &str) -> Result<&Role, CatalogError> {
        self.roles.get(key).ok_or_else(|| {
            let keys: Vec<&str> = self.roles.keys().map(String::as_str).collect();
            CatalogError::Invalid(format!("no role {key:?}; roles: {}", keys.join(", ")))
        })
    }

    /// The role whose card says how a review runs: the reviewer, or who has its duties here.
    pub fn peer(&self) -> &'static str {
        CompanyRoles::of(self.roles.keys().map(|role| (role.as_str(), false)))
            .holder(REVIEWER)
    }

    /// The role `key` when it may review a PR: the one a review runs by, or one whose position works in flow step 8, with
    /// the card it reviews with.
    pub fn reviewer(&self, key: &str) -> Result<&Role, CatalogError> {
        let role = self.role(key)?;
        let reviews = |role: &Role| role.key == self.peer() || role.reviews();
        if !reviews(role) {
            let lenses: Vec<&str> = self
                .roles
                .values()
                .filter(|r| reviews(r))
                .map(|r| r.key.as_str())
                .collect();
            return Err(CatalogError::Invalid(format!(
                "{key} does not review a PR in docs/org.md; --lens takes {}",
                lenses.join(", ")
            )));
        }
        Ok(role)
    }
}
