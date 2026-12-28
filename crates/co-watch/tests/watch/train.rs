//! The duty that keeps the versions of `co` coming.

use std::{
    fs,
    io,
    mem,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Refusal,
    Repo,
    Whole as _,
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
    train::{
        Drives,
        End,
        LastCall,
        Opened,
        Train,
        TrainNews,
        TrainTold,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::deploys::event;

/// What the duty had done: `start`, or the request it offered.
#[derive(Clone, Default)]
struct Did(Arc<Mutex<Vec<String>>>);

impl Drives for Did {
    fn start(&self) -> io::Result<()> {
        self.0.lock().whole().push("start".to_owned());
        Ok(())
    }

    fn offer(&self, opened: &Opened) -> Result<(), Refusal> {
        self.0.lock().whole().push(opened.pr.to_string());
        Ok(())
    }

    fn looked(&self) {
        self.0.lock().whole().push("looked".to_owned());
    }
}

/// The files of the workflows that release a version and that check a commit.
const FILES: (&str, &str) = ("release.yml", "ci.yml");

fn repo(name: &str) -> Repo {
    name.parse().expect("a repository")
}

/// A duty with its record, and the file of the last call.
struct Line {
    _folder: TempDir,
    file: PathBuf,
    did: Did,
    train: Train<Did>,
    news: TrainNews,
    told: TrainTold,
    /// How many calls ended.
    ended: i64,
}

impl Line {
    fn open() -> Line {
        let folder = TempDir::new().expect("a folder");
        let file = folder.path().join("next.json");
        let (news, bell) = TrainNews::of(repo("acme/co"), FILES, repo("acme/company"));
        let did = Did::default();
        Line {
            train: Train::of(did.clone(), file.clone(), bell).expect("the duty"),
            _folder: folder,
            file,
            did,
            news,
            told: TrainTold::default(),
            ended: 0,
        }
    }

    /// What a pass does and tells.
    fn pass(&mut self) -> (Vec<String>, Vec<Tell>) {
        let tells = self
            .train
            .pass(&mut self.told, Timestamp::UNIX_EPOCH)
            .expect("a pass");
        (mem::take(&mut *self.did.0.lock().whole()), tells)
    }

    /// The same once a call ended with `end`.
    fn after(&mut self, end: End) -> (Vec<String>, Vec<Tell>) {
        self.ended += 1;
        let at = Timestamp::from_second(self.ended).expect("a time");
        LastCall { at, end }.keep(&self.file).expect("the end");
        self.pass()
    }
}

/// The merge of the next version waits for that look. Breaks: start again after each end; wait for news as the daemon
/// starts; say nothing of a look that failed.
#[test]
fn a_daemon_that_starts_and_a_version_that_is_live_begin_the_next() {
    let mut line = Line::open();

    assert_eq!(line.pass().0, ["start"]);
    assert_eq!(line.after(End::Live).0, ["looked", "start"]);
    assert_eq!(
        line.after(End::Stopped("a new fault".to_owned())).0,
        ["looked"]
    );
    for end in [End::Newest, End::Waits] {
        assert_eq!(line.after(end.clone()).0, [""; 0], "{end:?}");
    }
    assert_eq!(line.after(End::Answered).0, ["start"]);
    // What rang, or the hour.
    assert_eq!(line.pass().0, ["start"]);
}

/// Breaks: start at the end that names the time; look again no sooner than each hour; look again at that time once the call
/// after it began.
#[test]
fn a_version_that_may_be_built_later_begins_at_its_time() {
    let mut line = Line::open();
    line.pass();
    let (now, at) = (Timestamp::UNIX_EPOCH, Timestamp::from_second(300));
    let at = at.expect("a time");

    assert_eq!(line.after(End::Until(at)).0, [""; 0]);
    assert_eq!(line.train.next(now), Some(at));
    assert_eq!(line.pass().0, ["start"]);
    assert_eq!(line.train.next(now), None);
    line.after(End::Until(at));
    line.after(End::Waits);
    assert_eq!(line.train.next(now), None);
}

/// Break: tell of the same stop at each call.
#[test]
fn a_lead_hears_of_a_stop_once_until_the_way_goes_on() {
    let mut line = Line::open();
    let stop = || End::Stopped("the trial failed".to_owned());

    let told = line.after(stop()).1;
    let again = line.after(stop()).1;
    line.after(End::Newest);
    let anew = line.after(stop()).1;
    line.after(End::Answered);
    let answered = line.after(stop()).1;

    let [tell] = told.as_slice() else {
        panic!("one message: {told:?}");
    };
    assert!(
        tell.address == "team-lead" && tell.text.contains("the trial failed"),
        "{tell:?}"
    );
    assert_eq!((again.len(), anew.len(), answered.len()), (0, 1, 1));
}

/// Breaks: tell of a step that one call alone missed; tell of none that two in a row did.
#[test]
fn a_lead_hears_of_a_missed_step_once_the_next_call_misses_one_too() {
    let mut line = Line::open();
    let missed = |why: &str| End::Missed(why.to_owned());

    let once = line.after(missed("no answer")).1;
    line.after(End::Newest);
    let anew = line.after(missed("no answer")).1;
    let twice = line.after(missed("no route")).1;
    let again = line.after(missed("no route")).1;

    assert_eq!(
        (once.len(), anew.len(), twice.len(), again.len()),
        (0, 0, 1, 0)
    );
    assert!(twice[0].text.contains("no route"), "{twice:?}");
}

/// The end of the first call has to bring a pass, and a duty hears of no file that is not there as it starts. Breaks: lay
/// none; lay one over the end of a call.
#[test]
fn the_file_that_the_duty_follows_is_there_before_the_first_call() {
    let mut line = Line::open();
    assert!(line.train.follows().iter().all(|file| file.exists()));
    line.pass();
    line.after(End::Waits);

    let last = fs::read(&line.file).expect("the last call");
    let (_, bell) = TrainNews::of(repo("acme/co"), FILES, repo("acme/company"));
    Train::of(line.did.clone(), line.file.clone(), bell).expect("the duty anew");
    assert_eq!(fs::read(&line.file).expect("the last call"), last);
}

/// Break: offer a request at each pass.
#[test]
fn a_request_that_was_opened_is_offered_once() {
    let mut line = Line::open();
    line.pass();
    let link = "https://github.com/acme/company/pull/7";
    let opened = Opened {
        pr: link.parse().expect("a request"),
        head: "a".repeat(40).parse().expect("a commit"),
        passed: Vec::new(),
        laid: Vec::new(),
    };

    assert_eq!(line.after(End::Opened(opened)).0, [link]);
    assert_eq!(line.pass().0, ["start"]);
}

/// Breaks: ring at the start of a run; ring for another repository, another workflow or another branch; miss the end of the
/// checks on main.
#[test]
fn the_end_of_a_release_or_of_its_checks_and_a_push_to_the_company_s_main_ring() {
    let line = Line::open();
    let mut bell = line
        .train
        .news()
        .expect("a bell")
        .expect("the first call takes it");
    let ended = |repo, workflow: &str| GitHubEvent {
        going: false,
        workflow: Some(workflow.to_owned()),
        ..event(Kind::WorkflowRun, repo, "a")
    };
    let pushed = |repo, branch: &str| GitHubEvent {
        branch: Some(branch.to_owned()),
        ..event(Kind::Push, repo, "a")
    };

    line.news.hear(&ended("acme/co", "release.yml"));
    bell.wait().expect("it rang");
    line.news.hear(&pushed("acme/company", "main"));
    bell.wait().expect("it rang");
    let checked = |branch: &str| GitHubEvent {
        branch: Some(branch.to_owned()),
        ..ended("acme/co", "ci.yml")
    };
    line.news.hear(&checked("main"));
    bell.wait().expect("it rang");

    line.news.hear(&GitHubEvent {
        going: true,
        ..ended("acme/co", "release.yml")
    });
    line.news.hear(&ended("acme/co", "ci.yml"));
    line.news.hear(&checked("a-branch"));
    line.news.hear(&ended("acme/co", "other.yml"));
    line.news.hear(&ended("acme/other", "release.yml"));
    line.news.hear(&pushed("acme/co", "main"));
    line.news.hear(&pushed("acme/company", "tasks"));
    drop(line);
    bell.wait().expect_err("nothing rang since");
}
