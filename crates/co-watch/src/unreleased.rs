//! What is built and does not serve yet: what a setting switches off, what is on trial, as `unreleased.toml` says of each
//! switch, and what `main` has beyond the version that serves. A trial past its end asks its lead once.

use std::{
    collections::BTreeSet,
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    MemberName,
    TEAM_LEAD,
};
use co_github::github::pull_request::Compare;
use co_lints::{
    LintMode,
    LintRules,
    LintsError,
};
use co_messages::messages::record::Wake;
use co_store::{
    roster::RosterError,
    stamp::UtcDay as _,
    store::ReadStore,
};
use jiff::{
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};
use toml::{
    Table,
    Value,
};

use crate::{
    day::{
        DAY,
        NextDay as _,
    },
    duty::{
        Duty,
        Tell,
    },
};

/// The file of the lints, and its key that says whether anybody is asked.
const LINTS: &str = "lints.toml";
const ASKED: &str = "asked";
/// The key of a table that says what the table's feature does, and its word for nothing.
const MODE: &str = "mode";
const OFF: &str = "off";
/// The folder of the notes on what a version changes, and the file that a number's notes move into.
const NOTES: &str = "changes/";
const LOG: &str = "CHANGELOG.md";
/// How the name of a note ends whose change asks something of a company.
const DO: &str = ".do.md";

/// `build/unreleased.toml`: why each switch that is off is off, and who turns it on.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unreleased {
    /// The features, in the file's order.
    #[serde(default, rename = "feature")]
    features: Vec<Feature>,
}

/// A feature that is built and not on.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    name: Said,
    /// What it does for whoever has it.
    does: Said,
    /// Why it is not on.
    why: Said,
    /// What turns it on.
    needs: Said,
    /// Who turns it on: a member or a role.
    by: Said,
    /// What the settings say of it; none for a trial that no switch ends, which its last day does.
    switch: Option<Switch>,
    /// Its end and its lead, where it is on trial.
    trial: Option<Trial>,
}

/// A text that says something.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "String")]
struct Said(String);

/// Why a text of an entry is refused.
#[derive(Debug, thiserror::Error)]
#[error("it says nothing: a feature without a reason to be off goes on")]
struct SaysNothing;

impl TryFrom<String> for Said {
    type Error = SaysNothing;

    fn try_from(text: String) -> Result<Said, SaysNothing> {
        match text.trim().is_empty() {
            true => Err(SaysNothing),
            false => Ok(Said(text)),
        }
    }
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The place in the settings that turns a feature on.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    /// Its file in the build folder.
    file: String,
    /// Its key, each table before it and a dot between them: `lint.unused-code.mode`.
    key: String,
    /// What stands there as long as the feature is not on; none where nothing does.
    off: Option<Value>,
}

/// How long a feature is tried, and who then says what becomes of it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    /// Its last day.
    until: Date,
    /// The member who leads it.
    lead: MemberName,
}

impl Unreleased {
    /// The file's name in the build folder.
    pub const FILE: &str = "unreleased.toml";

    /// The file in `build`; none where the company has none.
    pub fn of(build: &Build) -> Result<Option<Unreleased>, ConfigError> {
        build.read_if_there(Unreleased::FILE)
    }

    /// The features that the settings in `build` keep off, those on trial apart: a feature whose switch is on serves, whatever
    /// its entry says.
    pub fn split(&self, build: &Build) -> Result<[Vec<&Feature>; 2], LintsError> {
        let mut split = [Vec::new(), Vec::new()];
        let [off, tried] = &mut split;
        for feature in &self.features {
            if feature.waits(build)? {
                match feature.trial {
                    Some(_) => tried.push(feature),
                    None => off.push(feature),
                }
            }
        }
        Ok(split)
    }

    /// What of the entries is not true of `build`: one whose switch is on, and each of the switches `off` without one.
    pub fn faults(
        &self,
        build: &Build,
        off: &[Switch],
    ) -> Result<Vec<String>, LintsError> {
        let mut faults = Vec::new();
        for feature in &self.features {
            let name = &feature.name;
            match &feature.switch {
                Some(switch) if !switch.is_off(build)? => faults
                    .push(format!("{name} is on, by {switch}: take its entry out")),
                None if feature.trial.is_none() => faults.push(format!(
                    "{name} names no switch, and no trial with a last day: nobody sees when it is on"
                )),
                Some(_) | None => {}
            }
        }
        let said = |switch: &&Switch| {
            let mut features = self.features.iter();
            features.any(|feature| {
                let own = feature.switch.as_ref();
                own.is_some_and(|own| own.same_place(switch))
            })
        };
        faults.extend(off.iter().filter(|switch| !said(switch)).map(|switch| {
            format!("{switch} is off, and no entry says why, what it needs and who turns it on")
        }));
        Ok(faults)
    }
}

impl Feature {
    /// Whether it does not serve yet.
    fn waits(&self, build: &Build) -> Result<bool, LintsError> {
        self.switch
            .as_ref()
            .map_or(Ok(true), |switch| switch.is_off(build))
    }
}

impl Switch {
    /// The switch `key` of `file`, where `off` stands as long as it is off.
    pub fn of(file: &str, key: &str, off: Option<&Value>) -> Switch {
        Switch {
            file: file.to_owned(),
            key: key.to_owned(),
            off: off.cloned(),
        }
    }

    /// Each `mode` that is `off` in the build file `file`; of the lints also each that starts so, and `asked` where nobody
    /// is.
    pub fn modes(build: &Build, file: &str) -> Result<Vec<Switch>, LintsError> {
        let Some(table) = build.read_if_there::<Table>(file)? else {
            return Ok(Vec::new());
        };
        let mut off = Vec::new();
        let mut open = vec![(String::new(), &table)];
        while let Some((above, table)) = open.pop() {
            for (key, value) in table {
                match value {
                    Value::Table(under) => open.push((format!("{above}{key}."), under)),
                    Value::String(word) if key == MODE && word == OFF => {
                        off.push(Switch::of(file, &format!("{above}{key}"), Some(value)))
                    }
                    _ => {}
                }
            }
        }
        if file == LINTS {
            match LintRules::of(build)?.off() {
                None => off.push(Switch::of(file, ASKED, table.get(ASKED))),
                Some(lints) => {
                    let lints = lints.into_iter();
                    let lints = lints.map(|lint| format!("lint.{}.{MODE}", lint.name));
                    let unsaid: Vec<Switch> = lints
                        .filter(|key| off.iter().all(|said| said.key != *key))
                        .map(|key| Switch::of(file, &key, None))
                        .collect();
                    off.extend(unsaid);
                }
            }
        }
        Ok(off)
    }

    fn same_place(&self, other: &Switch) -> bool {
        self.file == other.file && self.key == other.key
    }

    /// Whether the settings in `build` keep it off now.
    fn is_off(&self, build: &Build) -> Result<bool, LintsError> {
        let table = build
            .read_if_there::<Table>(&self.file)?
            .unwrap_or_default();
        let mut parts = self.key.split('.');
        let first = parts.next().and_then(|part| table.get(part));
        let stands = first.and_then(|first| {
            parts.try_fold(first, |above, part| above.as_table()?.get(part))
        });
        // What the file of the lints leaves out, they do by themselves.
        if stands.is_none() && self.file == LINTS {
            let rules = LintRules::of(build)?;
            let lint = self.key.strip_prefix("lint.");
            return Ok(match lint.and_then(|key| key.strip_suffix(".mode")) {
                Some(name) => rules.mode(name) == LintMode::Off,
                None => rules.off().is_none(),
            });
        }
        // A trial that was switched off is off, whatever its entry has there. A `mode` above every table that the file leaves
        // out is off.
        let is_mode = self.key.rsplit('.').next() == Some(MODE);
        let off = |value: &Value| value.as_str() == Some(OFF);
        if is_mode && stands.map_or(self.key == MODE, off) {
            return Ok(true);
        }
        // A guard that is `false` and one that the file leaves out are the same.
        let says = |value: &&Value| Switch::turns_on(value);
        Ok(stands.filter(says) == self.off.as_ref().filter(says))
    }

    /// Whether `value` turns a guard on: `false` does not, nor does a list that names nobody.
    pub fn turns_on(value: &Value) -> bool {
        value.as_bool() != Some(false)
            && value.as_array().is_none_or(|named| !named.is_empty())
    }
}

impl fmt::Display for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` of {}", self.key, self.file)
    }
}

impl fmt::Display for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Feature {
            name,
            does,
            why,
            needs,
            by,
            switch: _,
            trial,
        } = self;
        write!(
            f,
            "- {name}: {does}\n  Not on: {why}\n  To turn it on: {needs}\n  By: {by}"
        )?;
        match trial {
            Some(Trial { until, lead }) => {
                write!(f, "\n  On trial until {until}, led by {lead}")
            }
            None => Ok(()),
        }
    }
}

/// What a change of `main` is called in the notes that wait for a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    /// Each change, by the first words of its note, and what a company does beside the version.
    pub titles: Vec<String>,
    /// The files whose notes GitHub did not tell.
    pub untold: Vec<String>,
}

impl Merged {
    /// What `compare` adds to the notes. A note that a number moved into the log is in both, so it is news only where the
    /// version that serves did not have it.
    pub fn of(compare: &Compare) -> Merged {
        let mut added = Vec::new();
        let mut before = BTreeSet::new();
        let mut untold = Vec::new();
        for file in &compare.files {
            let name = file.filename.as_str();
            let note = name.starts_with(NOTES) && name.ends_with(".md");
            if !note && name != LOG {
                continue;
            }
            let Some(patch) = &file.patch else {
                untold.push(name.to_owned());
                continue;
            };
            let then = match name.ends_with(DO) {
                true => "; it asks something of us first",
                false => "",
            };
            let titles = Merged::titles(patch, '+').into_iter();
            added.extend(titles.map(|title| (title, then)));
            before.extend(Merged::titles(patch, '-'));
        }
        let mut told = BTreeSet::new();
        added.retain(|(title, _)| !before.contains(title) && told.insert(title.clone()));
        let titles = added.into_iter();
        Merged {
            titles: titles.map(|(title, then)| title + then).collect(),
            untold,
        }
    }

    /// The first words of each item among the lines of `patch` that begin with `side`.
    fn titles(patch: &str, side: char) -> Vec<String> {
        let mut items: Vec<String> = Vec::new();
        for line in patch.lines().filter_map(|line| line.strip_prefix(side)) {
            match (line.strip_prefix("- "), items.last_mut()) {
                (Some(first), _) => items.push(first.to_owned()),
                (None, Some(item)) if line.starts_with(' ') => {
                    item.push(' ');
                    item.push_str(line.trim());
                }
                _ => {}
            }
        }
        items.iter().map(|item| Merged::title(item)).collect()
    }

    /// The words that an item sets in bold at its start, else its first sentence.
    fn title(item: &str) -> String {
        let bold = item
            .strip_prefix("**")
            .and_then(|item| item.split_once("**"));
        let title = match bold {
            Some((title, _)) => title,
            None => item.split_once(". ").map_or(item, |(first, _)| first),
        };
        title.trim_end_matches([':', '.', ',']).to_owned()
    }
}

/// The duty over the trials: past the end of one, its lead is asked once what becomes of it.
pub struct Trials {
    /// The settings, read anew at each pass.
    pub build: Build,
    /// Whose roster says whether the lead is still there.
    pub store: Arc<ReadStore>,
}

/// A trial whose lead was asked, by its feature and its last day: one that goes on until a later day is asked about again.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Asked {
    name: String,
    until: Date,
}

/// Why a pass over the trials failed.
#[derive(Debug, thiserror::Error)]
pub enum TrialsError {
    /// The settings do not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
    /// The roster does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The settings of the lints do not read.
    #[error(transparent)]
    Lints(#[from] LintsError),
}

impl Duty for Trials {
    const NAME: &'static str = "trials";
    const EVERY: Duration = DAY;
    type Told = BTreeSet<Asked>;
    type Error = TrialsError;

    /// When the next UTC day starts.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        now.next_day()
    }

    fn pass(
        &mut self,
        told: &mut BTreeSet<Asked>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, TrialsError> {
        let unreleased = Unreleased::of(&self.build)?.unwrap_or_default();
        let [_, tried] = unreleased.split(&self.build)?;
        let today = now.utc_day();
        let mut asks = Vec::new();
        let mut over = BTreeSet::new();
        for feature in tried {
            let Some(Trial { until, lead }) = &feature.trial else {
                continue;
            };
            if *until >= today {
                continue;
            }
            let asked = Asked {
                name: feature.name.to_string(),
                until: *until,
            };
            if !told.contains(&asked) {
                let there = self.store.roster()?.member(lead.as_str()).is_some();
                let address = if there { lead.as_str() } else { TEAM_LEAD };
                let (place, ends) = match &feature.switch {
                    Some(switch) => (
                        format!("Its switch is {switch}. "),
                        "take `trial` out or give it a later `until`",
                    ),
                    // Without a switch its last day alone ends it.
                    None => (
                        String::new(),
                        "give it a later `until`, or take the entry out",
                    ),
                };
                let text = format!(
                    "**The trial of {} is over since {until}: turn it on, or say why not.**\n{feature}\n{place}To say why not, \
                     write it in its `why` in build/{}, and {ends}.",
                    feature.name,
                    Unreleased::FILE
                );
                asks.push(Tell::ask(address, text, Wake::Now));
            }
            over.insert(asked);
        }
        *told = over;
        Ok(asks)
    }
}
