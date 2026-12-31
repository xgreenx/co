//! What is built and does not serve yet: what a setting switches off, what is on trial, as `unreleased.toml` says of each
//! switch, and what `main` has beyond the version that serves. A trial past its end asks its lead once.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    MANAGER,
    MemberName,
    NOTE_ASKS,
    NOTES,
    Positions,
    SwitchPosition,
    TEAM_LEAD,
};
use co_github::github::pull_request::Compare;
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
    de::IgnoredAny,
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

/// The file that a number's notes move into.
const LOG: &str = "CHANGELOG.md";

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
    /// An older version read here what stands there as long as the feature is off.
    #[serde(default, rename = "off")]
    _off: IgnoredAny,
}

/// How each switch of the settings stands, by its file.
#[derive(Clone, Debug, Default)]
pub struct Switched {
    /// Of the files that are there and read.
    here: BTreeMap<String, Positions>,
    /// Of those that are not there, as the program takes them then.
    without_file: BTreeMap<String, Positions>,
}

impl Switched {
    /// Adds the `switches` of the file called `file`.
    pub fn add(&mut self, file: &str, switches: Positions) {
        self.here.insert(file.to_owned(), switches);
    }

    /// Adds how the `switches` of the file called `file`, which is not there, stand without it. Nobody is asked why one of
    /// them is off.
    pub fn add_without_file(&mut self, file: &str, switches: Positions) {
        self.without_file.insert(file.to_owned(), switches);
    }

    /// How `switch` stands: off too where nothing is known of its file. None where the file has no such switch.
    fn stands(&self, switch: &Switch) -> Option<SwitchPosition> {
        let of_file = self.here.get(&switch.file);
        let Some(switches) = of_file.or_else(|| self.without_file.get(&switch.file))
        else {
            return Some(SwitchPosition::Off);
        };
        let own = switches.iter().find(|(key, _)| *key == switch.key);
        own.map(|(_, stands)| *stands)
    }

    /// Each switch that is off in a file that is there, by its key and its file.
    fn off(&self) -> impl Iterator<Item = (&str, &str)> {
        self.here.iter().flat_map(|(file, switches)| {
            let off = switches
                .iter()
                .filter(|(_, stands)| *stands == SwitchPosition::Off);
            off.map(|(key, _)| (key.as_str(), file.as_str()))
        })
    }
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

    /// The features on trial. One whose switch is on is tried all the same, until its entry is taken out.
    pub fn tried(&self) -> impl Iterator<Item = &Feature> {
        self.features
            .iter()
            .filter(|feature| feature.trial.is_some())
    }

    /// The features beside them that do not serve as the switches in `switched` stand: one whose switch is on serves,
    /// whatever its entry says, and one whose switch is gone is told by [`Unreleased::gone`].
    pub fn off(&self, switched: &Switched) -> impl Iterator<Item = &Feature> {
        self.features.iter().filter(|feature| {
            let is_off = feature.switch.as_ref().is_none_or(|switch| {
                let stands = switched.stands(switch);
                stands.is_some_and(|stands| stands != SwitchPosition::On)
            });
            feature.trial.is_none() && is_off
        })
    }

    /// Each switch that is off in `switched` and has no entry.
    pub fn unsaid(&self, switched: &Switched) -> Vec<String> {
        let has_entry = |key: &str, file: &str| {
            let mut switches = self.features.iter().filter_map(|one| one.switch.as_ref());
            switches.any(|switch| switch.key == key && switch.file == file)
        };
        let unsaid = switched.off().filter(|(key, file)| !has_entry(key, file));
        unsaid
            .map(|(key, file)| format!("`{key}` of {file}"))
            .collect()
    }

    /// Each entry whose file has no such switch, as when this program knows it no longer. No fault: the version before asks
    /// for the entry until this one serves. Where the key is only spelled wrong, [`Unreleased::unsaid`] has the switch.
    pub fn gone(&self, switched: &Switched) -> Vec<String> {
        let gone = self.features.iter().filter_map(|feature| {
            let switch = feature.switch.as_ref()?;
            switched.stands(switch).is_none().then(|| {
                format!(
                    "{}: {} has no switch `{}`: take its entry out once this version serves",
                    feature.name, switch.file, switch.key
                )
            })
        });
        gone.collect()
    }

    /// What of the entries is not true of the switches in `switched`: one whose switch is on without a trial, one that names
    /// none, and each switch that is off without one.
    pub fn faults(&self, switched: &Switched) -> Vec<String> {
        let entries = self.features.iter().filter_map(|feature| {
            let name = &feature.name;
            let is_tried = feature.trial.is_some();
            let Some(switch) = &feature.switch else {
                return (!is_tried).then(|| format!(
                    "{name} names no switch, and no trial with a last day: nobody sees when it is on"
                ));
            };
            match switched.stands(switch) {
                Some(SwitchPosition::On) if !is_tried => {
                    Some(format!("{name} is on, by {switch}: take its entry out"))
                }
                Some(_) | None => None,
            }
        });
        let unsaid = self.unsaid(switched).into_iter().map(|switch| {
            format!("{switch} is off, and no entry says why, what it needs and who turns it on")
        });
        entries.chain(unsaid).collect()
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
            let then = match name.ends_with(NOTE_ASKS) {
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
}

impl Duty for Trials {
    const NAME: &'static str = "trials";
    const EVERY: Duration = DAY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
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
        let today = now.utc_day();
        let mut asks = Vec::new();
        let mut over = BTreeSet::new();
        for feature in unreleased.tried() {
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
                let roster = self.store.roster()?;
                let is_lead = roster
                    .member(lead.as_str())
                    .is_some_and(|one| [MANAGER, TEAM_LEAD].contains(&&*one.role));
                let address = if is_lead { lead.as_str() } else { TEAM_LEAD };
                let (place, ends) = match &feature.switch {
                    Some(switch) => (
                        format!(
                            "Its switch is {switch}: once that is on for good, take the entry out. "
                        ),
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
                asks.push(Tell::act(address, text, Wake::Now));
            }
            over.insert(asked);
        }
        *told = over;
        Ok(asks)
    }
}
