//! What a reviewer hears of a review that they began while its request was a draft.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::daemon::draftreviews::{
    DraftReviews,
    DraftReviewsTold,
    KnowsDrafts,
};
use co_core::{
    PullRequestRef,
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
        pull,
    },
};
use co_messages::members::KeptStaff;
use co_review::form::{
    DraftWords,
    Form as _,
    ReviewForm,
};
use co_store::{
    roster::FOLDER,
    store::StoreError,
};
use co_watch::duty::{
    Duty as _,
    Tell,
};
use jiff::Timestamp;
use tempfile::TempDir;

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
            state: self.home.path().join("state"),
        }
    }

    /// Where the reviewer's form lies, for `position` where it is given for one.
    fn form(&self, position: Option<&str>) -> PathBuf {
        ReviewForm::path(&self.home.path().join("work/auditor"), &pull(URL), position)
    }

    /// What a pass tells once the request stands so.
    fn hears(&self, told: &mut DraftReviewsTold, draft: Option<bool>) -> Vec<Tell> {
        *self.stands.0.lock().whole() = draft;
        self.duty()
            .pass(told, Timestamp::UNIX_EPOCH)
            .expect("a pass")
    }

    /// The file `name` of what an earlier version kept of `session`.
    fn kept(&self, session: &str, name: &str, text: &str) {
        let folder = self.home.path().join("state/draft-words").join(session);
        fs::create_dir_all(&folder).expect("a folder");
        fs::write(folder.join(name), text).expect("the words");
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
    for part in [URL, &path.display().to_string(), "co pr take", "co verdict"] {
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

/// Breaks: lose what an earlier version kept; read a position's words as the member's own; write over a form that lies there;
/// or read the folder at each pass.
#[test]
fn what_an_earlier_version_kept_goes_into_forms_once() {
    let case = Case::new();
    let mut told = DraftReviewsTold::default();
    let repo = pull(URL).repo.as_str().replace('/', "-");
    let number = pull(URL).number;
    let old = |note: &str| {
        format!(
            r#"{{"at":"{AT}","sha":"{HEAD}","decision":"changes","note":"{note}","text":null,"findings":null}}"#
        )
    };
    let own = format!("{repo}-{number}.json");
    case.kept("local_auditor", &own, &old("a race"));
    case.kept(
        "local_auditor",
        &format!("architect-{repo}-{number}.json"),
        &old("a second copy"),
    );
    case.kept(
        "local_auditor",
        &format!("{repo}-{number}0.json"),
        &old("over"),
    );
    case.kept("local_gone", &own, &old("nobody's"));

    assert_eq!(case.hears(&mut told, Some(false)).len(), 2);
    let read = |path: &Path| fs::read_to_string(path).expect("a form");
    assert!(read(&case.form(None)).contains("a race"));
    let position = read(&case.form(Some("architect")));
    assert!(position.contains("a second copy"), "{position}");
    let forms = fs::read_dir(case.home.path().join("work/auditor/forms"));
    assert_eq!(forms.expect("the forms").count(), 2);
    assert!(!case.home.path().join("state/draft-words").exists());

    case.kept("local_auditor", &own, &old("a later word"));
    case.hears(&mut told, Some(false));
    assert!(read(&case.form(None)).contains("a race"), "it stays");
}
