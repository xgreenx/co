//! The slow build duty: the file that slows the builds, kept as the staff log says.

use std::{
    fs::{
        self,
        File,
    },
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::At;
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
        Quieted,
    },
    store::{
        Store,
        StoreError,
    },
};
use co_watch::{
    duty::Duty,
    quiet::SlowBuilds,
};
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
        let line = Change::Quiet(Quieted { at, on, by, word })
            .line()
            .expect("a line");
        let written = self
            .store
            .log(FOLDER, "quiet", |_| Ok::<_, StoreError>(vec![line.clone()]));
        written.expect("the staff log");
    }

    /// Somebody writes the file, with `text`, `minutes` after [`NOW`].
    fn written(&self, text: &str, minutes: u64) {
        fs::write(&self.file, text).expect("the file");
        let file = File::options()
            .write(true)
            .open(&self.file)
            .expect("the file");
        file.set_modified(moment(minutes).into()).expect("its time");
    }

    /// Whether the file stands after a pass.
    fn slow(&self) -> bool {
        let mut duty = SlowBuilds {
            store: Arc::clone(self.store.reading()),
            file: self.file.clone(),
        };
        let told = duty.pass(&mut (), moment(60)).expect("a pass");
        assert_eq!(told, []);
        self.file.exists()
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
