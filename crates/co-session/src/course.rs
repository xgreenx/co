//! Whether a conversation runs on the model and the effort that are set for it, by the calls in its transcript.

use std::{
    collections::HashSet,
    fmt::{
        self,
        Display,
        Formatter,
    },
    fs::File,
    io,
};

use co_core::{
    Effort,
    IfThere as _,
    RoleSettings,
    company::WAKE_MODEL,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    backwards::Backwards,
    refusal::{
        ANSWER,
        is_synthetic,
    },
    transcript::Transcript,
};

/// The lines that hold an answer, or what may change the model before one.
const KINDS: &[&[u8]] = &[
    ANSWER,
    br#""subtype":"model_refusal_fallback""#,
    br#""hookEvent":"SessionStart""#,
];
/// The system line Claude Code writes as it goes on with another model after a refusal.
const FALLBACK: &str = "model_refusal_fallback";
/// What a setting adds to a model's id for its larger context; an answer names the id alone.
const LARGER: &str = "[1m]";

/// The model and the effort that are set for a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Assigned {
    /// The model's id.
    pub model: String,
    /// The effort.
    pub effort: Effort,
}

impl Assigned {
    /// Those of a member whose role has `settings`: the model that members work with, and the role's effort.
    pub fn of(settings: &RoleSettings) -> Assigned {
        Assigned {
            model: WAKE_MODEL.to_string(),
            effort: settings.effort,
        }
    }

    /// Whether a call ran as assigned. One without an effort is judged by its model alone.
    pub fn is(&self, on: &RanOn) -> bool {
        let model = self.model.as_str();
        on.model == model.strip_suffix(LARGER).unwrap_or(model)
            && on
                .effort
                .as_ref()
                .is_none_or(|effort| *effort == self.effort.to_string())
    }
}

/// The model and the effort of a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RanOn {
    /// The model's id.
    pub model: String,
    /// The effort, as Claude Code writes it; none where the line does not say.
    pub effort: Option<String>,
}

/// What the transcript shows right before the first call that ran on something else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Before {
    /// The safeguards refused an answer, and Claude Code went on with another model.
    Refusal,
    /// The session started, by Claude Code's word for how: `startup`, `resume`, `clear` or `compact`.
    Start(String),
    /// Another such call, older than the read went back.
    Earlier,
    /// None of these.
    Nothing,
}

impl Display for Before {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Before::Refusal => f.write_str(
                "Right before, the safeguards refused an answer and Claude Code changed the model",
            ),
            Before::Start(how) => write!(f, "Right before, its session started ({how})"),
            Before::Earlier => {
                f.write_str("It ran so before that too, further back than was read")
            }
            Before::Nothing => f.write_str("Its transcript shows no cause right before"),
        }
    }
}

/// The calls since the last one that ran as assigned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Astray {
    /// What the last of them ran on.
    pub on: RanOn,
    /// When the first of them answered.
    pub since: Timestamp,
    /// When the last of them did.
    pub last: Timestamp,
    /// How many they are.
    pub calls: usize,
    /// What stood before the first.
    pub before: Before,
    /// Whether a call that ran as assigned came before the first, in the same conversation.
    pub after_right: bool,
}

/// A line of one of [`KINDS`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_api_error_message: bool,
    subtype: Option<String>,
    timestamp: Option<Timestamp>,
    effort: Option<String>,
    message: Option<Answer>,
    attachment: Option<Hook>,
}

#[derive(Deserialize)]
struct Answer {
    id: Option<String>,
    model: Option<String>,
}

/// A hook's result.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hook {
    /// The event and how it came about, such as `SessionStart:resume`.
    hook_name: Option<String>,
}

impl Entry {
    /// What it says of the time before the call after it.
    fn before(&self) -> Option<Before> {
        if self.subtype.as_deref() == Some(FALLBACK) {
            return Some(Before::Refusal);
        }
        let name = self.attachment.as_ref()?.hook_name.as_deref()?;
        let how = name.strip_prefix("SessionStart:")?;
        Some(Before::Start(how.to_owned()))
    }

    /// The model's call that it is a line of: its answer's id, when, and what it ran on.
    fn call(self) -> Option<(String, Timestamp, RanOn)> {
        let Answer { id, model } = self.message?;
        if is_synthetic(self.is_api_error_message, model.as_deref()) {
            return None;
        }
        let on = RanOn {
            model: model?,
            effort: self.effort,
        };
        Some((id?, self.timestamp?, on))
    }
}

impl Transcript {
    /// What the main conversation's last call ran on; none before the first one, and of a transcript that is gone.
    pub fn last_on(&self) -> io::Result<Option<RanOn>> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(None);
        };
        for entry in Backwards::<Entry>::before(file, u64::MAX, &[ANSWER])? {
            let entry = entry?;
            if !entry.is_sidechain
                && let Some((_, _, on)) = entry.call()
            {
                return Ok(Some(on));
            }
        }
        Ok(None)
    }

    /// The main conversation's calls from `from` on since the last one that ran as `assigned`; none where that one is
    /// the last, before the first call, and of a transcript that is gone. A long conversation takes seconds to read
    /// whole, which `from` bounds.
    pub fn astray(
        &self,
        assigned: &Assigned,
        from: Timestamp,
    ) -> io::Result<Option<Astray>> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(None);
        };
        let mut calls = HashSet::new();
        let mut astray: Option<Astray> = None;
        for entry in Backwards::<Entry>::before(file, u64::MAX, KINDS)? {
            let entry = entry?;
            if entry.is_sidechain {
                continue;
            }
            if let Some(before) = entry.before() {
                // The one nearest to the first call counts.
                if let Some(astray) = &mut astray
                    && astray.before == Before::Nothing
                {
                    astray.before = before;
                }
                continue;
            }
            let Some((id, at, on)) = entry.call() else {
                continue;
            };
            if assigned.is(&on) {
                if let Some(astray) = &mut astray {
                    astray.after_right = true;
                }
                break;
            }
            if at < from {
                if let Some(astray) = &mut astray {
                    astray.before = Before::Earlier;
                }
                break;
            }
            calls.insert(id);
            let (on, last) = astray.map_or((on, at), |later| (later.on, later.last));
            astray = Some(Astray {
                on,
                since: at,
                last,
                calls: calls.len(),
                before: Before::Nothing,
                after_right: false,
            });
        }
        Ok(astray)
    }
}
