//! Which settings each member's session runs with, by the stamp its hooks hand over with an ask, beside that of the main
//! checkout's settings now. It is kept in memory: a member's next ask says it anew.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Mutex,
};

use co_core::{
    MemberName,
    SettingsStamp,
    Whole as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

/// How long a session has to take new settings over, and how often one that has nothing else to ask compares its own with
/// them.
pub const PATIENCE: SignedDuration = SignedDuration::from_mins(10);

/// The stamps the members' sessions run with.
pub struct Stamps {
    /// The main checkout's settings.
    file: PathBuf,
    /// What each member's session said last, and when.
    heard: Mutex<BTreeMap<MemberName, (Option<SettingsStamp>, Timestamp)>>,
}

impl Stamps {
    /// Those beside the settings in `file`; no member has said one.
    pub fn of(file: PathBuf) -> Stamps {
        Stamps {
            file,
            heard: Mutex::default(),
        }
    }

    /// The session of `member` runs with the settings of `stamp` at `now`, or with some that have none.
    pub fn hear(
        &self,
        member: &MemberName,
        stamp: Option<SettingsStamp>,
        now: Timestamp,
    ) {
        self.heard
            .lock()
            .whole()
            .insert(member.clone(), (stamp, now));
    }

    /// The stamp of the main checkout's settings now; none where the file does not read or holds none.
    pub fn now(&self) -> Option<SettingsStamp> {
        SettingsStamp::in_file(&self.file)
    }

    /// The members whose session said another stamp than `now` last, each with when it did.
    pub fn others(&self, now: &SettingsStamp) -> BTreeMap<MemberName, Timestamp> {
        let heard = self.heard.lock().whole();
        heard
            .iter()
            .filter(|(_, (stamp, _))| stamp.as_ref() != Some(now))
            .map(|(member, (_, at))| (member.clone(), *at))
            .collect()
    }
}
