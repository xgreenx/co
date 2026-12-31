//! The team lead of a request hears which files the lints can't read for a fault of the tool or of the commit before it.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::Duration,
};

use co_core::{
    MANAGER,
    NamesChange as _,
    Refusal,
    UnreadFiles,
};
use co_lints::{
    Gap,
    LintRules,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_store::settings::Settings;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        PassError,
        Tell,
    },
    lints::HeadLooks,
};

/// How often the record is looked at. The lints try a gap once more after five minutes, so that one which stands at two
/// looks was tried again in between.
const EVERY: Duration = Duration::from_secs(6 * 60);

/// The duty.
pub struct LintGaps {
    /// What the lints said of each open request and change.
    pub looks: HeadLooks,
    /// The tasks, which name the team leads and the files that they let pass.
    pub staff: Arc<KeptStaff>,
    /// Who is off, and which lints refuse.
    pub settings: Settings,
}

/// The files of each open request and change that the tool keeps from a lint, by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintGapsTold {
    /// Those of the last look.
    pub seen: BTreeMap<String, UnreadFiles>,
    /// Those that its team lead heard of.
    pub told: BTreeMap<String, UnreadFiles>,
}

impl Duty for LintGaps {
    const NAME: &'static str = "lint-gaps";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    const PAUSE: Duration = EVERY;
    type Told = LintGapsTold;
    type Error = PassError;

    fn pass(
        &mut self,
        told: &mut LintGapsTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let settings = self.settings.now();
        let rules = LintRules::of(&settings.build).map_err(Refusal::of)?;
        // Before the first look nothing is known, so what was told stands.
        let Some(open) = self.looks.unread_by_tool(&rules) else {
            return Ok(Vec::new());
        };
        // One that waits for its look, as after a start or a push, may have the same files.
        told.told.retain(|link, _| {
            link.parse()
                .is_ok_and(|name| !self.looks.is_settled(&name, &rules))
        });
        let before = std::mem::take(&mut told.seen);
        self.staff
            .read(|index, roster| {
                let gone = roster.gone(&settings.limits);
                let mut tells = Vec::new();
                for (name, head, files) in open {
                    let (link, change) = (name.to_string(), name.change());
                    told.seen.insert(link.clone(), files.clone());
                    let Some(task) = index.task_of(&change.subject()).ok().flatten() else {
                        continue;
                    };
                    // Nothing of a stranger's request is compiled by itself, and its author merges it.
                    if task.outside.contains_key(&change) {
                        continue;
                    }
                    let passed = task.lints_passed.get(&change);
                    let passed = passed.map(|passed| passed.at(&head)).unwrap_or_default();
                    // A file that passes at this commit alone is told again at the next.
                    let mut heard = told.told.remove(&link).unwrap_or_default();
                    heard.leave(&passed);
                    let mut quiet = heard.clone();
                    quiet.join(&passed);
                    let stood = before.get(&link).is_some_and(|before| files.is_in(before));
                    let gap = self.looks.stops(&change, &head, &quiet);
                    if let Some(gap) = gap.filter(|gap| stood && gap.is_for_a_lead()) {
                        let lead = task.lead(&gone).unwrap_or(MANAGER).to_owned();
                        let of = match gap {
                            Gap::Base(_) => "the commit before its change",
                            _ => "the tool",
                        };
                        let text = format!(
                            "**{link} waits for a fault of {of},** which its author can't mend: {}",
                            gap.told(&change)
                        );
                        tells.push(Tell::act(lead, text, Wake::Now));
                        heard.join(&files);
                    }
                    if !heard.0.is_empty() {
                        told.told.insert(link, heard);
                    }
                }
                tells
            })
            .map_err(PassError::from)
    }
}
