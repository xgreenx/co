//! What a reviewer hears of a review that they began while its request was a draft.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_cli::cmd::daemon::draftreviews::{
    DraftReviews,
    DraftReviewsTold,
    KnowsDrafts,
};
use co_core::{
    Designs,
    PrRow,
    PrTagged,
    PullRequestRef,
    ScopePlaces,
    Whole as _,
};
use co_fixtures::{
    staff::hired,
    tasks::{
        AT,
        HEAD,
        TaskFolder,
        URL,
        commit_id,
        linked,
        pull,
        session,
    },
};
use co_messages::{
    members::KeptStaff,
    msg::notices::About,
};
use co_review::form::{
    DraftWords,
    Form as _,
    ReviewForm,
};
use co_store::{
    action::Action,
    roster::FOLDER,
    store::StoreError,
};
use co_watch::duty::{
    Duty as _,
    Tell,
};
use jiff::Timestamp;
use nix::{
    sys::stat::Mode,
    unistd::mkfifo,
};
use tempfile::TempDir;

/// How long a pass may take that waits on nothing.
const PASS: Duration = Duration::from_secs(20);

/// Whether the one request is a draft, as a test sets it.
#[derive(Clone, Default)]
struct Stands(Arc<Mutex<Option<bool>>>);

impl KnowsDrafts for Stands {
    fn is_draft(&self, _: &PullRequestRef) -> Option<bool> {
        *self.0.lock().whole()
    }
}

/// A store whose task links the request, a reviewer on its staff, and the folders of both.
struct Case {
    tasks: TaskFolder,
    home: TempDir,
    stands: Stands,
}

impl Case {
    fn new() -> Case {
        let tasks = TaskFolder::open();
        tasks.staffed();
        let line = hired(AT, "local_auditor", "auditor", "security-auditor");
        tasks
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the staff's log");
        Case {
            tasks,
            home: TempDir::new().expect("a folder"),
            stands: Stands::default(),
        }
    }

    fn duty(&self) -> DraftReviews {
        let store = self.tasks.shared();
        DraftReviews {
            staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            drafts: Arc::new(self.stands.clone()),
            work: self.home.path().join("work"),
        }
    }

    /// Where the reviewer's form lies, for `position` where it is given for one.
    fn form(&self, position: Option<&str>) -> PathBuf {
        ReviewForm::path(&self.home.path().join("work/auditor"), &pull(URL), position)
    }

    /// The request is the design of a row, which `member` linked as theirs.
    fn writes_the_design(&self, member: &str) {
        let of = PrRow {
            url: pull(URL).into(),
            row: "Menu".to_owned(),
            beside: Vec::new(),
        };
        let seat = PrTagged {
            url: pull(URL).into(),
            importance: Designs::seat("architect"),
            groups: vec![vec!["architect".to_owned()]],
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        for body in [linked(URL), of.into(), seat.into()] {
            let written = self.tasks.append("T-0001", &session(member), body, None);
            written.expect("an event");
        }
    }

    /// What a pass tells once the request stands so.
    fn hears(&self, told: &mut DraftReviewsTold, draft: Option<bool>) -> Vec<Tell> {
        *self.stands.0.lock().whole() = draft;
        self.duty()
            .pass(told, Timestamp::UNIX_EPOCH)
            .expect("a pass")
    }
}

fn words(note: &str) -> DraftWords {
    DraftWords {
        sha: commit_id(HEAD),
        decision: None,
        note: note.to_owned(),
        text: None,
        findings: None,
    }
}

/// Breaks: say nothing, or each minute, or while nobody knows how the request stands; say it of a form that was written once the
/// request was ready; or stay silent when it was a draft once more.
#[test]
fn a_reviewer_hears_once_that_the_request_of_their_form_is_ready() {
    let case = Case::new();
    let mut told = DraftReviewsTold::default();
    let path = case.form(None);
    let task = "T-0001".parse().expect("a task");
    let mut form = words("a race")
        .form(task, &pull(URL), None)
        .expect("a form");
    form.write(&path).expect("written");

    for unready in [None, Some(true)] {
        assert_eq!(case.hears(&mut told, unready), [], "{unready:?}");
    }
    let sent = case.hears(&mut told, Some(false));
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert_eq!(tell.address, "local_auditor");
    let review = Action::review("security-auditor", pull(URL).into());
    assert_eq!(
        tell.on,
        About::Call(review),
        "whoever works on the request has no such form"
    );
    for part in [
        URL,
        &path.display().to_string(),
        "co pr take",
        "--last` hands it in",
    ] {
        assert!(tell.text.contains(part), "{part}: {}", tell.text);
    }
    for quiet in [Some(false), None, Some(false), Some(true)] {
        assert_eq!(case.hears(&mut told, quiet), [], "{quiet:?}");
    }
    assert_eq!(case.hears(&mut told, Some(false)).len(), 1, "ready anew");

    form.draft = false;
    form.write(&path).expect("written");
    assert_eq!(case.hears(&mut told, Some(false)), []);
    assert_eq!(told, DraftReviewsTold::default());
}

/// Break: call the author of a design to the form that its take wrote while it was a draft.
#[test]
fn who_wrote_a_design_hears_of_no_review_of_it() {
    let case = Case::new();
    let task = "T-0001".parse().expect("a task");
    let form = words("a race").form(task, &pull(URL), None);
    form.expect("a form")
        .write(&case.form(None))
        .expect("written");
    case.writes_the_design("local_auditor");
    let sent = case.hears(&mut DraftReviewsTold::default(), Some(false));
    assert_eq!(sent, []);
}

/// Breaks: open a pipe among the forms as a file, which waits for a writer for good.
#[test]
fn a_pipe_among_the_forms_holds_no_pass() {
    let case = Case::new();
    let task = "T-0001".parse().expect("a task");
    let form = words("a race").form(task, &pull(URL), None);
    let path = case.form(None);
    form.expect("a form").write(&path).expect("written");
    mkfifo(&path.with_file_name("a-pipe.json"), Mode::S_IRUSR).expect("a pipe");
    *case.stands.0.lock().whole() = Some(false);

    let mut duty = case.duty();
    let (done, passed) = mpsc::channel();
    thread::spawn(move || {
        let told = duty.pass(&mut DraftReviewsTold::default(), Timestamp::UNIX_EPOCH);
        done.send(told.expect("a pass"))
    });
    let sent = passed.recv_timeout(PASS).expect("a pass that ends");
    assert_eq!(sent.len(), 1, "{sent:?}");
}

/// Breaks: fail the pass for each member where the forms of one do not read; or forget what that one heard, and tell it again.
#[test]
fn a_member_whose_forms_do_not_read_is_passed_over() {
    let case = Case::new();
    let hired = hired(AT, "local_reviewer", "reviewer", "reviewer");
    let store = case.tasks.store();
    store
        .log(FOLDER, "staff", |_| {
            Ok::<_, StoreError>(vec![hired.clone()])
        })
        .expect("the staff's log");
    let form = words("a race").form("T-0001".parse().expect("a task"), &pull(URL), None);
    let form = form.expect("a form");
    form.write(&case.form(None)).expect("written");
    let mut told = DraftReviewsTold::default();
    assert_eq!(case.hears(&mut told, Some(false)).len(), 1);

    let forms = case.home.path().join("work/auditor/forms");
    let aside = forms.with_file_name("aside");
    fs::rename(&forms, &aside).expect("moved");
    fs::write(&forms, "no folder").expect("a file in its place");
    let other =
        ReviewForm::path(&case.home.path().join("work/reviewer"), &pull(URL), None);
    form.write(&other).expect("written");
    let sent = case.hears(&mut told, Some(false));
    let addresses: Vec<&str> = sent.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(addresses, ["local_reviewer"]);

    fs::remove_file(&forms).expect("the file");
    fs::rename(&aside, &forms).expect("moved back");
    assert_eq!(case.hears(&mut told, Some(false)), [], "heard already");
}
