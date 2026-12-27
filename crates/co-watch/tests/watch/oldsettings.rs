//! Which members the team lead hears of as on with older settings, and when.

use std::{
    error::Error,
    fs,
    sync::Arc,
};

use co_core::{
    MemberName,
    SettingsStamp,
    TEAM_LEAD,
};
use co_messages::msg::stamps::Stamps;
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    oldsettings::{
        Beside,
        OldSettings,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

/// The settings of a main checkout, what the members' sessions said, and what the duty told.
struct Office {
    folder: TempDir,
    stamps: Arc<Stamps>,
    told: Option<Beside>,
}

impl Office {
    fn open() -> Result<Office, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let stamps = Arc::new(Stamps::of(folder.path().join("settings.json")));
        Ok(Office {
            folder,
            stamps,
            told: None,
        })
    }

    /// The main checkout has the settings that say `words`: their stamp.
    fn has(&self, words: &str) -> Result<SettingsStamp, Box<dyn Error>> {
        let text =
            format!(r#"{{"env": {{"CO_SETTINGS_STAMP": ""}}, "words": "{words}"}}"#);
        let stamp = SettingsStamp::of(&text);
        let text = stamp.put(&text).ok_or("a place for the stamp")?;
        fs::write(self.folder.path().join("settings.json"), text)?;
        Ok(stamp)
    }

    /// The session of `member` calls at `minute` with `stamp`.
    fn calls(
        &self,
        member: &str,
        stamp: Option<&SettingsStamp>,
        minute: i64,
    ) -> Result<(), Box<dyn Error>> {
        let member: MemberName = member.parse()?;
        self.stamps.hear(&member, stamp.cloned(), at(minute));
        Ok(())
    }

    /// Whom a pass at `minute` tells the lead of, the members of each message together.
    fn pass(&mut self, minute: i64) -> Vec<String> {
        let Ok(tells) =
            OldSettings(Arc::clone(&self.stamps)).pass(&mut self.told, at(minute));
        let of = |tell: &Tell| {
            assert!(tell.notice && tell.address == TEAM_LEAD, "{tell:?}");
            let (_, rest) = tell.text.split_once("settings: ").unwrap_or_default();
            let (names, _) = rest.split_once(".**").unwrap_or_default();
            names.to_owned()
        };
        tells.iter().map(of).collect()
    }
}

/// So many minutes after the start.
fn at(minute: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minute)
}

/// Breaks: tell at the first pass; tell of one that has not called since; tell at each pass, once for all stamps, or in a message for each member; or
/// take a session without a stamp for a new one.
#[test]
fn the_lead_hears_once_of_a_session_that_calls_on_with_older_settings()
-> Result<(), Box<dyn Error>> {
    let mut office = Office::open()?;
    let nobody: [String; 0] = [];
    let first = office.has("first")?;
    for member in ["ada", "bo", "cy"] {
        office.calls(member, Some(&first), 0)?;
    }
    assert_eq!(office.pass(0), nobody);

    let second = office.has("second")?;
    assert_eq!(office.pass(20), nobody, "new to the pass");
    office.calls("ada", Some(&first), 29)?;
    office.calls("bo", Some(&second), 31)?;
    office.calls("dee", None, 31)?;
    assert_eq!(
        office.pass(31),
        ["dee"],
        "ada may take it over yet, cy rests"
    );
    office.calls("ada", Some(&first), 32)?;
    office.calls("dee", None, 33)?;
    assert_eq!(office.pass(35), ["ada"]);
    office.calls("ada", Some(&first), 39)?;
    assert_eq!(office.pass(40), nobody, "told once");

    office.has("third")?;
    assert_eq!(office.pass(45), nobody);
    office.calls("ada", Some(&first), 56)?;
    office.calls("dee", None, 57)?;
    assert_eq!(
        office.pass(60),
        ["ada, dee"],
        "once more for another stamp, in one message"
    );
    Ok(())
}

/// Break: compare with no stamp, and every session is behind until the settings have one.
#[test]
fn settings_without_a_stamp_leave_nobody_behind() -> Result<(), Box<dyn Error>> {
    let mut office = Office::open()?;
    fs::write(office.folder.path().join("settings.json"), "{}")?;
    office.calls("ada", None, 0)?;
    office.pass(0);
    office.calls("ada", None, 30)?;
    assert!(office.pass(31).is_empty());
    Ok(())
}
