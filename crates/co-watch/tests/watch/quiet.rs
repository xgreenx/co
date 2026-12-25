//! The slow build duty: the file that slows the builds, kept as the staff log says.

use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_core::{At, TEAM_LEAD};
use co_run::Busy;
use co_store::log::LogRow as _;
use co_store::roster::{Change, FOLDER, Quieted};
use co_store::store::{Store, StoreError};
use co_watch::duty::{Duty, Tell};
use co_watch::load::{Load, LoadError, Program};
use co_watch::quiet::{SlowBuilds, Spell};
use jiff::Timestamp;
use tempfile::TempDir;

const NOW: &str = "2026-12-23T18:00:00+00:00";

/// A store and the file beside it.
struct Mac {
    _folder: TempDir,
    store: Arc<Store>,
    file: PathBuf,
}

impl Mac {
    fn new() -> Mac {
        let folder = tempfile::tempdir().expect("a folder");
        Mac {
            store: Arc::new(Store::folder(folder.path().join("tasks"))),
            file: folder.path().join("quiet"),
            _folder: folder,
        }
    }

    /// Somebody says that the builds go slowly, or not, `minutes` after [`NOW`].
    fn says(&self, on: bool, minutes: u64) {
        let (by, word) = ("manager".to_owned(), None);
        let at = At::from(moment(minutes));
        let line = Change::Quiet(Quieted { at, on, by, word }).line().expect("a line");
        let written = self.store.log(FOLDER, "quiet", |_| Ok::<_, StoreError>(vec![line]));
        written.expect("the staff log");
    }

    /// Somebody writes the file, with `text`, `minutes` after [`NOW`].
    fn written(&self, text: &str, minutes: u64) {
        fs::write(&self.file, text).expect("the file");
        let file = File::options().write(true).open(&self.file).expect("the file");
        file.set_modified(moment(minutes).into()).expect("its time");
    }

    /// Whether the file stands after a pass.
    fn slow(&self) -> bool {
        assert_eq!(self.reads(0.0, &mut None, 60), []);
        self.file.exists()
    }

    /// What a pass tells that reads `load`, `minutes` after [`NOW`].
    fn reads(&self, load: f64, spell: &mut Option<Spell>, minutes: u64) -> Vec<Tell> {
        let busy = Busy {
            above: 40,
            after: Duration::from_secs(2 * 60),
            below: 20,
            rest: Duration::from_secs(10 * 60),
        };
        self.passes(Some(busy), load, spell, minutes)
    }

    /// [`Mac::reads`] with these settings.
    fn passes(&self, busy: Option<Busy>, load: f64, spell: &mut Option<Spell>, minutes: u64) -> Vec<Tell> {
        let mut duty = SlowBuilds {
            store: Arc::clone(self.store.reading()),
            file: self.file.clone(),
            busy,
            load: Loaded(load),
        };
        duty.pass(spell, moment(minutes)).expect("a pass")
    }

    /// Whether the file stands after a pass a minute that reads each of `loads`, the first one `from` minutes after
    /// [`NOW`].
    fn stands(&self, loads: impl IntoIterator<Item = f64>, spell: &mut Option<Spell>, from: u64) -> Vec<bool> {
        let passes = loads.into_iter().zip(from..).map(|(load, minute)| {
            self.reads(load, spell, minute);
            self.file.exists()
        });
        passes.collect()
    }
}

/// A machine with this load, on which one program of a member's and one of nobody's run.
struct Loaded(f64);

impl Load for Loaded {
    fn load(&self) -> f64 {
        self.0
    }

    fn busiest(&self, _: usize) -> Result<Vec<Program>, LoadError> {
        let program = |name: &str, percent, member: Option<&str>| Program {
            name: name.to_owned(),
            percent,
            member: member.map(str::to_owned),
        };
        Ok(vec![program("rustc", 98.4, Some("ada")), program("mds", 30.0, None)])
    }
}

fn moment(minutes: u64) -> Timestamp {
    NOW.parse::<Timestamp>().expect("a moment") + Duration::from_secs(60 * minutes)
}

/// Break: write the file at the press alone, and whoever removes it takes the owner's press back; or leave it the time of
/// the pass, and it outlives a word of full speed.
#[test]
fn a_removed_file_comes_back_until_the_log_says_otherwise() {
    let mac = Mac::new();
    assert!(!mac.slow());
    mac.says(true, 0);
    assert!(mac.slow());
    fs::remove_file(&mac.file).expect("the file goes");
    assert!(mac.slow());

    mac.says(false, 0);
    assert!(!mac.slow());
}

/// Break: keep the time of a file that stands already, and one written by hand while the word is slow stays for good.
#[test]
fn a_file_written_by_hand_under_a_slow_word_goes_with_it() {
    let mac = Mac::new();
    mac.says(true, 0);
    mac.written("", 2);
    assert!(mac.slow());
    mac.says(false, 1);
    assert!(!mac.slow());
}

/// Break: remove any file once the log says full speed, and nobody can slow the builds by hand again.
#[test]
fn a_file_written_by_hand_after_full_speed_stays() {
    let mac = Mac::new();
    mac.written("", 0);
    assert!(mac.slow(), "nobody said anything yet");
    mac.says(false, 1);
    assert!(!mac.slow());
    mac.written("", 2);
    assert!(mac.slow());
}

/// Break: leave out the look at its size, and a wrong path in the settings loses a file.
#[test]
fn a_file_that_holds_something_is_never_removed() {
    let mac = Mac::new();
    mac.written("text", 0);
    mac.says(false, 1);
    assert!(mac.slow());
}

/// Break: slow the builds at the first high load, and each short peak slows them.
#[test]
fn a_load_that_stays_high_slows_the_builds() {
    let mac = Mac::new();
    assert_eq!(mac.stands([41.0, 90.0, 90.0], &mut None, 0), [false, false, true]);
}

/// Break: leave out the rest, and the builds go at full speed at the first low load, which slowing them brought about.
#[test]
fn full_speed_comes_back_after_a_rest() {
    let mac = Mac::new();
    let spell = &mut None;
    mac.stands([50.0; 3], spell, 0);
    let rest = mac.stands([19.0; 11], spell, 3);
    assert_eq!(rest, [[true; 10].as_slice(), &[false]].concat());
}

/// Break: keep the first high or low minute through the ones between, and the builds turn slow and fast with each jump.
#[test]
fn a_load_that_jumps_to_and_fro_turns_nothing() {
    let mac = Mac::new();
    let spell = &mut None;
    let jumps = [90.0, 90.0, 30.0, 10.0].into_iter().cycle();
    assert_eq!(mac.stands(jumps.clone().take(40), spell, 0), [false; 40]);
    mac.stands([90.0; 3], spell, 40);
    assert_eq!(mac.stands(jumps.take(40), spell, 43), [true; 40]);
}

/// Break: remove the file without the look at whose it is, and the load ends what somebody turned on by hand, by the file
/// or by the log.
#[test]
fn slow_builds_by_hand_outlast_the_load() {
    let spike = [[90.0; 3].as_slice(), &[1.0; 12]].concat();
    let by_file = Mac::new();
    by_file.written("", 0);
    assert!(by_file.stands(spike.clone(), &mut None, 1).iter().all(|stands| *stands));

    let touched = Mac::new();
    let spell = &mut None;
    touched.stands([90.0; 3], spell, 0);
    let file = File::options().write(true).open(&touched.file).expect("the file");
    file.set_modified(moment(3).into()).expect("its time");
    assert!(touched.stands([1.0; 12], spell, 4).iter().all(|stands| *stands));

    let by_word = Mac::new();
    let spell = &mut None;
    by_word.stands([90.0; 3], spell, 0);
    by_word.says(true, 3);
    assert!(by_word.stands([1.0; 12], spell, 4).iter().all(|stands| *stands));
}

/// Break: let the load slow the builds again while it is still high, and nobody can bring full speed back; or leave a file
/// with the load's words to the log's care no more, and the word does nothing.
#[test]
fn full_speed_by_hand_holds_until_the_next_spell() {
    let mac = Mac::new();
    let spell = &mut None;
    mac.stands([90.0; 3], spell, 0);
    mac.says(false, 3);
    assert_eq!(mac.stands([90.0; 5], spell, 3), [false; 5]);
    mac.stands([1.0; 11], spell, 8);
    assert_eq!(mac.stands([90.0; 3], spell, 19), [false, false, true]);
}

/// Break: tell at each turn, and a lead hears it every few minutes on a restless day.
#[test]
fn a_lead_hears_the_first_turn_of_an_hour() {
    let mac = Mac::new();
    let spell = &mut None;
    let mut told = |from: u64| -> Vec<Tell> {
        let high = (from..from + 3)
            .flat_map(|minute| mac.reads(90.0, spell, minute))
            .collect();
        mac.stands([1.0; 11], spell, from + 3);
        high
    };
    let first = told(0);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].address, TEAM_LEAD);
    let programs = "\n- rustc 98 %, ada\n- mds 30 %, no member's";
    assert!(first[0].text.ends_with(programs), "{}", first[0].text);
    assert_eq!(told(20), []);
    assert_eq!(told(62).len(), 1);
}

/// A pass whose message did not go out leaves its record as it was, though its file stands.
/// Break: tell only of a file this pass wrote, and nobody hears of it.
#[test]
fn a_message_that_did_not_go_out_goes_at_the_next_pass() {
    let mac = Mac::new();
    let spell = &mut None;
    mac.stands([90.0; 2], spell, 0);
    let before = spell.clone();
    assert_eq!(mac.reads(90.0, spell, 2).len(), 1);
    *spell = before;
    assert_eq!(mac.reads(90.0, spell, 3).len(), 1);
    assert!(mac.stands([1.0; 11], spell, 4).ends_with(&[false]));
}

/// Break: return at once without settings, and a machine whose settings lose the row while it is busy stays slow for good.
#[test]
fn settings_without_the_row_end_what_the_load_began() {
    let mac = Mac::new();
    let spell = &mut None;
    assert_eq!(mac.stands([90.0; 3], spell, 0), [false, false, true]);
    assert_eq!(mac.passes(None, 90.0, spell, 3), []);
    assert!(!mac.file.exists());
}
