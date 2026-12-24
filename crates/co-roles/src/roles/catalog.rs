//! `build/roles.toml` and the positions table of `docs/org.md`, checked against each other at load.

use std::path::Path;
use std::sync::LazyLock;

use co_core::{Build, ConfigError, DEVELOPER, Effort, REVIEWER, Refusal, Sha, ShortSha as _, pattern};
use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize;
use thiserror::Error;

/// The models a role may run on.
pub const MODELS: [&str; 5] = ["opus", "sonnet", "haiku", "fable", "inherit"];
/// The company's organisation, beside the build folder: its positions table names each role's card.
const ORG: &str = "../docs/org.md";
/// The role catalog, in the build folder.
const ROLES: &str = "roles.toml";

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

impl From<CatalogError> for Refusal {
    fn from(error: CatalogError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// A section of a personality file a session reads at start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Section {
    /// The file, relative to the personality repository.
    pub file: String,
    /// The section's heading line.
    pub heading: String,
}

/// The personality commit the company's cards are built from, and what it exports.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Pin {
    /// The personality repository, `owner/repo`.
    pub repo: String,
    /// The full commit.
    pub commit: Sha,
    /// The paths exported, each a file, a folder or a glob.
    pub paths: Vec<String>,
    /// The sections every session reads at start.
    pub start: Vec<Section>,
}

impl Pin {
    /// The commit's first seven characters.
    pub fn short(&self) -> &str {
        self.commit.as_str().short_sha()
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
            let cards: Vec<String> = CARD.captures_iter(&row["cards"]).map(|c| c[1].to_owned()).collect();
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
            return Err(CatalogError::Invalid(format!("each read row is [when, what]: {bad:?}")));
        }
        let pairs = rows.into_iter().filter_map(|row| <[String; 2]>::try_from(row).ok());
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
    /// A company brief in place of a personality card: the role is no copy of the
    /// owner, and `card` is the brief's name.
    pub brief: String,
}

impl Role {
    /// Whether it may review a PR: its position works in flow step 8, and this is the card it reviews with. A
    /// position with two cards reviews with the second: "`developer`, and `reviewer` when reviewing a peer".
    fn reviews(&self) -> bool {
        let cards = &self.position.cards;
        REVIEW_STEP.is_match(&self.position.steps) && (cards.len() == 1 || cards.first() != Some(&self.card))
    }
}

/// `roles.toml` as written.
#[derive(Deserialize)]
struct RawCatalog {
    personality: Pin,
    common: RawCommon,
    role: IndexMap<String, RawRole>,
}

/// The reads every role shares.
#[derive(Deserialize)]
struct RawCommon {
    read: Vec<Vec<String>>,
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
}

impl RawRole {
    /// The role `key` as written, at the one row of `positions` that holds its card; or why it is none.
    fn role(self, key: String, positions: &IndexMap<String, Position>) -> Result<Role, CatalogError> {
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
        let rows: Vec<&Position> = positions.values().filter(|p| p.cards.contains(&card)).collect();
        let [position] = rows.as_slice() else {
            return Err(CatalogError::Invalid(format!(
                "role {key}: card {card:?} is in {} rows of docs/org.md, not one",
                rows.len()
            )));
        };
        if !MODELS.contains(&self.model.as_str()) {
            let mut models = MODELS;
            models.sort_unstable();
            return Err(CatalogError::Invalid(format!(
                "role {key}: model {:?} is not one of {models:?}",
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
            brief: self.brief.unwrap_or_default(),
        })
    }
}

/// Every role, its card's position in `docs/org.md`, and the personality pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    /// The personality commit the cards come from.
    pub pin: Pin,
    /// The files every role opens, and when.
    pub common_read: Vec<Read>,
    /// Each role by key, in `roles.toml`'s order.
    pub roles: IndexMap<String, Role>,
}

impl Catalog {
    /// The catalog of `build`, or why its `roles.toml` and `docs/org.md` disagree.
    pub fn load(build: &Build) -> Result<Catalog, CatalogError> {
        Catalog::of(&build.text(ROLES)?, &build.text(ORG)?)
    }

    /// The catalog of `roles`, a `roles.toml`, and `org`, a `docs/org.md`, or why they disagree.
    pub(crate) fn of(roles: &str, org: &str) -> Result<Catalog, CatalogError> {
        let raw: RawCatalog = toml::from_str(roles).map_err(|e| ConfigError::Toml {
            name: ROLES.to_owned(),
            source: Box::new(e),
        })?;
        let positions = Position::table(org);
        Ok(Catalog {
            pin: raw.personality,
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

    /// The role whose card says how a review runs: the reviewer, else the developer, who reviews a peer's.
    pub fn peer(&self) -> &'static str {
        if self.roles.contains_key(REVIEWER) {
            REVIEWER
        } else {
            DEVELOPER
        }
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
