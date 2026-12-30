//! What the team lead of a request hears of files that the tool keeps from a lint.

use co_callers::NoIndex;
use co_core::{
    Build,
    Config,
    LintsPassed,
    PrOutside,
    Sha,
    ShortSha as _,
    StaffLimits,
    UnreadFiles,
};
use co_fixtures::tasks::{
    URL,
    pull,
    session,
};
use co_lints::Gap;
use co_store::settings::{
    Settings,
    SettingsSet,
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    lint_gaps::{
        LintGaps,
        LintGapsTold,
    },
    lints::HeadLooks,
};
use jiff::Timestamp;

use crate::lints::{
    Case,
    NEXT,
};

impl Case {
    /// Its request at a head and on a base that the tool can't build, and that head.
    fn hindered(&self) -> Sha {
        let head = self.push(NEXT.file, "pub fn next(row: &Row) {}\n");
        self.never_builds(&head);
        head
    }

    /// What the duty tells in one pass over what the lints said, as it starts anew.
    fn gaps_told(&self, told: &mut LintGapsTold) -> Vec<Tell> {
        let mut duty = LintGaps {
            looks: self.looks.clone(),
            staff: self.staff(),
            settings: Settings::from(SettingsSet {
                build: self.build.clone(),
                config: Config::load(&Build::compiled()).expect("the build's tables"),
                limits: StaffLimits::default(),
            }),
        };
        duty.pass(told, Timestamp::UNIX_EPOCH).expect("a pass")
    }
}

/// Breaks: tell of a gap at its first look, or at each; tell its author; tell of one that the change itself brought; or pass
/// over a draft, which `gh pr ready` refuses for it.
#[test]
fn the_team_lead_hears_once_of_what_the_tool_can_not_read() {
    for draft in [false, true] {
        let mut case = Case::new();
        let mut told = LintGapsTold::default();
        let head = case.hindered();
        case.drafts(draft);
        assert_eq!(case.gaps_told(&mut told), [], "nobody looked");
        case.pass(&head);
        assert_eq!(case.gaps_told(&mut told), [], "it is tried once more");
        let sent = case.gaps_told(&mut told);
        let [tell] = sent.as_slice() else {
            panic!("one message, draft {draft}: {sent:?}")
        };
        assert_eq!(tell.address, "local_team-lead");
        for part in [NEXT.file, "no such crate", "co pr pass"] {
            assert!(tell.text.contains(part), "{part}: {}", tell.text);
        }
        assert_eq!(case.gaps_told(&mut told), [], "the same files");
    }
}

/// Breaks: forget what was told while the request waits for its look, as after a start or a push; or keep it once the lints
/// read the files.
#[test]
fn the_team_lead_hears_of_the_same_files_once_across_starts_and_pushes() {
    let mut case = Case::new();
    let mut told = LintGapsTold::default();
    let head = case.hindered();
    case.pass(&head);
    case.gaps_told(&mut told);
    assert_eq!(case.gaps_told(&mut told).len(), 1);

    case.looks = HeadLooks::default();
    let open = case.open.0.lock().expect("the requests").take();
    case.pass_unread();
    assert_eq!(case.gaps_told(&mut told), [], "nobody knows what is open");
    *case.open.0.lock().expect("the requests") = open;
    case.pass_unread();
    assert_eq!(case.gaps_told(&mut told), [], "nobody looked");
    case.pass(&head);
    for _ in 0..2 {
        assert_eq!(case.gaps_told(&mut told), [], "the same files");
    }

    case.shelf()
        .keep(&Case::index(&case.base, &[]), None)
        .expect("kept");
    case.built(&head, &[]);
    case.pass(&head);
    assert_eq!(case.gaps_told(&mut told), []);
    assert_eq!(told, LintGapsTold::default(), "they are read");
}

/// The code before a change does not compile, and that of the change does. Breaks: call it a fault of the tool, or one that a
/// later try mends; leave out the commit or why; or let a merge go unheard, one from outside too: a stranger chooses the
/// commit that they branch from.
#[test]
fn a_fault_of_the_commit_before_a_change_is_told_as_its_own() {
    const OLD: &str = "onchain/program/src/lib.rs";
    for outside in [false, true] {
        let mut case = Case::new();
        let mut told = LintGapsTold::default();
        let head = case.push(OLD, "pub fn old(row: &Row) { row.old() }\n");
        case.lacks_its_code(&case.base, "error: no `rail` beside it", false);
        if outside {
            case.opened_outside();
        }
        case.built(&head, &[]);
        case.pass(&head);
        let stop = case
            .looks
            .stops(&pull(URL).into(), &head, &UnreadFiles::default());
        case.gaps_told(&mut told);
        let sent = case.gaps_told(&mut told);
        assert!(matches!(stop, Some(Gap::Base(_))), "{stop:?}");
        let [tell] = sent.as_slice() else {
            panic!("one message: {sent:?}")
        };
        let commit = case.base.short_sha();
        for part in [OLD, commit, "no `rail`", "co pr pass"] {
            assert!(tell.text.contains(part), "{part}: {}", tell.text);
        }
        for wrong in ["fault of the tool", "tried again", "or after it"] {
            assert!(!tell.text.contains(wrong), "{wrong}: {}", tell.text);
        }
        let passed = case.unread();
        assert_eq!(case.looks.stops(&pull(URL).into(), &head, &passed), None);
    }
}

/// Break: call what a later try may read in the commit before a change a fault of that commit.
#[test]
fn what_a_later_try_may_read_is_no_fault_of_the_commit_before() {
    let mut case = Case::new();
    let head = case.push(
        "onchain/program/src/lib.rs",
        "pub fn old(row: &Row) { row.old() }\n",
    );
    case.lacks_its_code(&case.base, "error: no network", true);
    case.built(&head, &[]);
    case.pass(&head);
    let stop = case
        .looks
        .stops(&pull(URL).into(), &head, &UnreadFiles::default());
    assert!(matches!(stop, Some(Gap::Tool(_))), "{stop:?}");
}

/// Breaks: tell a team lead of a request from outside that a task follows, of which nothing is compiled by itself and which its
/// author merges; or pass over one of ours that no task calls a stranger's.
#[test]
fn nobody_hears_of_the_gaps_of_a_request_from_outside() {
    for outside in [true, false] {
        let mut case = Case::new();
        let mut told = LintGapsTold::default();
        if outside {
            let opened = PrOutside {
                url: pull(URL),
                author: "someone".to_owned(),
            };
            let by = session("local_team-lead");
            let tasks = &case.desk.tasks;
            tasks
                .append("T-0001", &by, opened.into(), None)
                .expect("whose it is");
        }
        let head = case.hindered();
        case.pass(&head);
        let sent = [0, 1, 2].map(|_| case.gaps_told(&mut told).len());
        let expected = if outside { [0, 0, 0] } else { [0, 1, 0] };
        assert_eq!(sent, expected, "outside {outside}");
    }
}

/// Breaks: ask a team lead for the files that they let pass between the first look and the second.
#[test]
fn the_team_lead_hears_nothing_of_a_file_that_they_let_pass() {
    let mut case = Case::new();
    let mut told = LintGapsTold::default();
    let head = case.hindered();
    case.pass(&head);
    assert_eq!(case.gaps_told(&mut told), []);
    let passed = LintsPassed {
        url: pull(URL).into(),
        sha: None,
        files: case.unread(),
        because: "the crate comes tomorrow".to_owned(),
    };
    case.desk
        .tasks
        .append("T-0001", &session("local_team-lead"), passed.into(), None)
        .expect("a pass");
    for _ in 0..2 {
        assert_eq!(case.gaps_told(&mut told), []);
    }
}

/// Breaks: say nothing of a file at a later commit that was let pass at one alone, so that its merge waits unheard; or tell of
/// it at each look.
#[test]
fn the_team_lead_hears_again_of_a_file_that_passed_at_one_commit() {
    let mut case = Case::new();
    let mut told = LintGapsTold::default();
    let head = case.hindered();
    case.pass(&head);
    let mut hears = |case: &Case| [0, 1, 2].map(|_| case.gaps_told(&mut told).len());
    assert_eq!(hears(&case), [0, 1, 0]);
    let passed = LintsPassed {
        url: pull(URL).into(),
        sha: Some(head),
        files: case.unread(),
        because: "I read it".to_owned(),
    };
    case.desk
        .tasks
        .append("T-0001", &session("local_team-lead"), passed.into(), None)
        .expect("a pass");
    assert_eq!(hears(&case), [0, 0, 0], "it passes here");
    let next = case.push(NEXT.file, "pub fn next(row: &mut Row) {}\n");
    case.never_builds(&next);
    case.pass(&next);
    assert_eq!(hears(&case).iter().sum::<usize>(), 1, "once more");
}

/// Breaks: pass over a change that no pull request shows; name no command that takes its number; keep it from its merge for
/// a file that its team lead let pass; or let a find in that file through with it.
#[test]
fn the_team_lead_lets_a_file_of_a_change_pass() {
    let mut case = Case::new();
    let mut told = LintGapsTold::default();
    let head = case.opens("pub fn next(row: &Row) {}\n");
    case.never_builds(&head);
    case.pass_here();
    assert_eq!(case.gaps_told(&mut told), [], "it is tried once more");
    let sent = case.gaps_told(&mut told);
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert_eq!(tell.address, "local_team-lead");
    let command = "`co pr pass C-0001 --file";
    assert!(tell.text.contains(command), "{}", tell.text);

    let files = case.unread();
    let none = UnreadFiles::default();
    assert!(matches!(
        case.stops_change(&head, &none),
        Some(Gap::Tool(_))
    ));
    assert_eq!(case.stops_change(&head, &files), None);
    let more = case.opens("pub fn next(row: Row) {}\n");
    case.shelf()
        .keep(&Case::index(&case.base, &[]), None)
        .expect("kept");
    case.built(&more, &[NEXT]);
    case.pass_here();
    let stop = case.stops_change(&more, &files);
    assert!(matches!(stop, Some(Gap::Author(_))), "{stop:?}");
}

/// Breaks: take a build that fails at each try for one that is on its way, so that nobody hears why the request waits; or
/// tell of it at each try.
#[test]
fn the_team_lead_hears_once_of_a_build_that_fails_at_each_try() {
    let mut case = Case::new();
    let mut told = LintGapsTold::default();
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    case.pass(&head);
    assert_eq!(case.gaps_told(&mut told), []);
    assert_eq!(case.gaps_told(&mut told), [], "nobody tried yet");
    let mut sent = Vec::new();
    for hour in 1..=4 {
        let not_now = NoIndex::NotNow {
            why: "no compiler is installed".to_owned(),
            again: Timestamp::from_second(hour * 60 * 60).expect("a time"),
        };
        case.shelf()
            .keep_none(&head, Some(&case.base), not_now)
            .expect("kept");
        case.pass(&head);
        sent.extend(case.gaps_told(&mut told));
    }
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert!(
        tell.text.contains("no compiler is installed"),
        "{}",
        tell.text
    );
}
