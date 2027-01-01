//! The conflicts of the open requests: who hears of one, when, and what it says, over a repository git fetches from.

use co_fixtures::{
    github::APP_LOGIN,
    settings::settings,
};
use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    Body,
    PrLinked,
    PrState,
    PullRequestRef,
    Repo,
    Sha,
    StaffLimits,
    company::OWNER,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
        Repo as _,
    },
    tasks::{
        HEAD,
        REPO,
        TaskFolder,
        URL,
        blocker,
        commit_id,
        resolved,
        session,
    },
};
use co_github::{
    Act,
    FetchLogin,
    Head,
    Landed as Brought,
    Login,
    MergeMethod,
    Mirrors,
    Size,
    Source,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::{
            Awaited,
            Record,
            Wake,
        },
        room::Room,
    },
};
use co_store::{
    called::called,
    settings::Settings,
};
use co_watch::{
    conflicts::{
        ConflictNews,
        Conflicts,
        ConflictsTold,
        Tried,
        given::Landed,
    },
    duty::{
        Duty as _,
        Tell,
        To,
    },
    event::GitHubEvent,
    hook::Kind,
    onduty::OnDuty,
    prs::Hears as _,
};
use jiff::Timestamp;

use crate::{
    letgo::LetGo,
    moves::room,
};

mod ahead;

const NOW: &str = "2026-12-20T10:00:00Z";
/// The developer who linked [`URL`].
const AUTHOR: &str = "local_developer";
const FILE: &str = "a.txt";

/// The staffed task, whose request 9 changes the first line of [`FILE`], and the duty over it.
struct Desk {
    tasks: TaskFolder,
    news: ConflictNews,
    duty: Conflicts<FakeGitHub>,
    told: ConflictsTold,
    room: Arc<Room>,
    mirrors: Mirrors,
}

impl Desk {
    /// The desk after a first look, which finds no conflict.
    fn open() -> Desk {
        Desk::of(|_| settings(StaffLimits::default()))
    }

    /// The desk after a first look, in a company with the settings that `settings` lays in a folder.
    fn of<S: Into<Settings>>(settings: impl FnOnce(&Path) -> S) -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        let root = tasks.suite().root().to_owned();
        let origin = root.join(format!("origin/{REPO}.git"));
        fs::create_dir_all(&origin).expect("the origin's folder");
        origin.run(&["init", "-q", "--bare", "-b", "main"]);
        let work = root.join("work");
        work.init("main");
        work.run(&["remote", "add", "origin", &origin.display().to_string()]);
        let mut github = FakeGitHub::new();
        github.head_states = [(
            URL.to_owned(),
            Head {
                sha: commit_id(HEAD),
                title: "Keys that turn".to_owned(),
                ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
                size: Size {
                    files: 1,
                    added: 1,
                    removed: 1,
                },
                state: PrState::Open,
                draft: false,
                fork: false,
                author: Login::from(APP_LOGIN),
                member: false,
                base: "main".to_owned(),
                branch: "feature".to_owned(),
                deleted_base: None,
                asked: Vec::new(),
            },
        )]
        .into();
        let (news, heard) = ConflictNews::of();
        let mirrors = Mirrors {
            folder: root.join("mirrors"),
            source: Source {
                address: format!("file://{}/", root.join("origin").display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        };
        let staff = Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading())));
        let room = room(&root.join("messages"));
        let mut desk = Desk {
            tasks,
            news,
            duty: Conflicts::of(
                Arc::new(github),
                OnDuty {
                    staff,
                    settings: settings(&root.join("build")).into(),
                },
                mirrors.clone(),
                heard,
                Arc::clone(&room),
            ),
            told: ConflictsTold::default(),
            room,
            mirrors,
        };
        desk.put(FILE, "one\ntwo\n");
        desk.lands("The start");
        desk.put(FILE, "the request\ntwo\n");
        desk.pushes();
        assert_eq!(desk.look(), []);
        desk
    }

    fn work(&self) -> PathBuf {
        self.tasks.suite().root().join("work")
    }

    fn origin(&self) -> PathBuf {
        self.tasks.suite().root().join("origin")
    }

    /// Has the work tree of the newest `main` hold `text` in `file`.
    fn put(&self, file: &str, text: &str) {
        fs::write(self.work().join(file), text).expect("a file");
    }

    /// Commits the work tree to `main`, and GitHub tells of the push. Of `what`, `The first line (#11)`, the commit holds the
    /// words alone, and GitHub tells the number of the request that brought it.
    fn lands(&mut self, what: &str) {
        let (subject, number) = match what.rsplit_once(" (#") {
            Some((subject, number)) => {
                (subject, number.trim_end_matches(')').parse().ok())
            }
            None => (what, None),
        };
        self.work().commit_paths(&["."], subject);
        let commit = commit_id(&self.work().head());
        let landed = Brought {
            tree: commit.clone(),
            parent: None,
            commit,
            pr: number.map(|number| PullRequestRef {
                repo: REPO.parse().expect("a repository"),
                number,
            }),
        };
        let github = Arc::get_mut(&mut self.duty.github).expect("no pass runs");
        github
            .merged_in
            .entry(REPO.to_owned())
            .or_default()
            .insert(0, landed);
        self.work()
            .run(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
        self.news.hear(&event(Kind::Push, None, Some("main")));
    }

    /// Commits the work tree as the request's new head, GitHub tells of it, and the work tree is `main` again.
    fn pushes(&mut self) {
        self.work().commit_paths(&["."], "The request");
        let work = self.work();
        work.run(&["push", "-q", "-f", "origin", "HEAD:refs/pull/9/head"]);
        self.head().sha = commit_id(&work.head());
        work.run(&["checkout", "-q", "--detach", "origin/main"]);
        self.news.hear(&event(Kind::PullRequest, Some(9), None));
    }

    /// The request as GitHub tells it.
    fn head(&mut self) -> &mut Head {
        let github = Arc::get_mut(&mut self.duty.github).expect("no pass runs");
        github.head_states.get_mut(URL).expect("the request")
    }

    /// Links request `n` to the task, at `head`.
    fn links(&mut self, n: u64, head: Head) {
        self.links_as(AUTHOR, n, head);
    }

    /// Has the member `author` link request `n` to the task, at `head`.
    fn links_as(&mut self, author: &str, n: u64, head: Head) {
        let linked = PrLinked {
            url: pull(n).into(),
            author: String::new(),
        };
        self.tasks
            .append("T-0001", &session(author), linked.into(), None)
            .expect("another request");
        self.stands(pull(n).to_string(), head);
        self.news.hear(&event(Kind::PullRequest, Some(n), None));
    }

    /// Has GitHub tell `head` of the request at `url`.
    fn stands(&mut self, url: String, head: Head) {
        let github = Arc::get_mut(&mut self.duty.github).expect("no pass runs");
        github.head_states.insert(url, head);
    }

    /// Which requests a merge of `n` by `how` would give a conflict.
    fn given(&self, n: u64, how: MergeMethod) -> Vec<u64> {
        let pr = pull(n);
        let head = self.told.0[&pr].head.clone();
        let given = self
            .told
            .given(&self.mirrors, &Landed { pr, head, how })
            .expect("a trial");
        assert_eq!(given.untried, []);
        given.conflicts.iter().map(|pr| pr.number).collect()
    }

    /// What the next pass tells.
    fn look(&mut self) -> Vec<Tell> {
        self.look_at(now())
    }

    fn look_at(&mut self, at: Timestamp) -> Vec<Tell> {
        self.duty.pass(&mut self.told, at).expect("a pass")
    }

    /// The files of the request's conflict; none where it has none.
    fn files(&self) -> Option<&[String]> {
        self.told
            .of(&pull(9))
            .map(|conflict| conflict.files.as_slice())
    }
}

fn pull(n: u64) -> PullRequestRef {
    let url = URL.replace("/9", &format!("/{n}"));
    url.parse().expect("a pull request")
}

fn now() -> Timestamp {
    NOW.parse().expect("a moment")
}

fn event(kind: Kind, number: Option<u64>, branch: Option<&str>) -> GitHubEvent {
    GitHubEvent {
        delivery: None,
        kind,
        repo: REPO.parse::<Repo>().expect("a repository"),
        number,
        head: None,
        outside: None,
        going: false,
        change: None,
        branch: branch.map(str::to_owned),
        workflow: None,
        base: None,
        draft: None,
    }
}

/// The message of the request's conflict in [`FILE`], brought by what `since` says.
fn conflict(since: &str) -> Tell {
    let text = format!(
        "T-0001: {URL} conflicts with `main` since {since}. Take `main` in and solve:\n- {FILE}"
    );
    Tell::act(at_its_work(), text, Wake::Now)
}

/// Whoever works on the request.
fn at_its_work() -> To {
    To::piece(AUTHOR, [URL.parse::<PullRequestRef>().expect("a request")])
}

/// Break: tell at each push to the base, name the newest commit, or keep the mark once the two merge again.
#[test]
fn the_merge_that_breaks_a_request_is_told_to_its_author_once() {
    let mut desk = Desk::open();
    desk.put("b.txt", "beside it\n");
    desk.lands("Beside it (#10)");
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    desk.put("b.txt", "more beside it\n");
    desk.lands("More beside it (#12)");
    let by = URL.replace("/9", "/11");
    assert_eq!(desk.look(), [conflict(&format!("{by} merged"))]);
    desk.put(FILE, "the base again\ntwo\n");
    desk.lands("The first line once more (#13)");
    assert_eq!(desk.look(), [], "it stands already");
    assert_eq!(desk.files(), Some(&[FILE.to_owned()][..]));
    desk.put(FILE, "both\ntwo\n");
    desk.pushes();
    assert_eq!(desk.look(), [], "nobody is told that it is gone");
    assert_eq!(desk.files(), None);
}

/// The kept merge says clean where git would find a conflict, so a second try shows. Breaks: try it all the same; or
/// pass over a merge of which one commit is another.
#[test]
fn a_merge_already_tried_is_not_tried_again() {
    let mut desk = Desk::open();
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    let base = commit_id(&desk.work().head());
    let head = desk.head().sha.clone();
    let request = desk.told.0.get_mut(&pull(9)).expect("the request");
    assert_ne!(
        request.tried.as_ref().map(|tried| &tried.base),
        Some(&base),
        "a new base is a new merge"
    );
    request.tried = Some(Tried { base, head });
    assert_eq!(desk.look(), []);
    desk.put("b.txt", "beside it\n");
    desk.lands("Beside it (#12)");
    let by = URL.replace("/9", "/11");
    assert_eq!(desk.look(), [conflict(&format!("{by} merged"))]);
}

/// Break: leave the item out, and the author gets approvals at a head that no button merges; or name one whose button
/// does something else; or keep it back for the open block, which the press alone ends.
#[test]
fn the_author_of_a_request_on_the_owner_s_list_hears_what_its_new_head_needs() {
    let mut desk = Desk::open();
    let head: Sha = desk.head().sha.clone();
    let item = |n, button| {
        Record::Awaited(Awaited {
            n,
            by: "local_manager".to_owned(),
            at: now().into(),
            what: "Merge the shop".to_owned(),
            recommend: "merge".parse().expect("an answer"),
            link: Some(pull(9)),
            run: None,
            details: None,
            button: Some(button),
        })
    };
    let approve = Act::Approve {
        pr: pull(9),
        head: head.clone(),
    };
    let merge = Act::Merge {
        pr: pull(9),
        head,
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    };
    desk.room
        .add(vec![item(1, approve), item(2, merge)])
        .expect("the items");
    let block = blocker("B1", &format!("{URL} waits on {OWNER}'s press."));
    let written =
        desk.tasks
            .append("T-0001", &session("local_team-lead"), block.into(), None);
    written.expect("the block");
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    let mut told = conflict(&format!("{} merged", URL.replace("/9", "/11")));
    told.text += &format!(
        "\nItem 2 of {OWNER}'s list merges one head alone. Once the approvals stand at your new one, ask the {} to \
         put it there anew.",
        called("manager")
    );
    assert_eq!(desk.look(), [told]);
}

/// Break: name the base's newest commit whatever brought it.
#[test]
fn a_conflict_the_request_s_own_push_brings_says_so() {
    let mut desk = Desk::open();
    desk.put("b.txt", "the base\n");
    desk.lands("Beside it (#10)");
    assert_eq!(desk.look(), []);
    desk.work().run(&["checkout", "-q", "--detach", "HEAD~"]);
    desk.put("b.txt", "the request\n");
    desk.pushes();
    let mut told = conflict("your last push");
    told.text = told.text.replace(FILE, "b.txt");
    assert_eq!(desk.look(), [told]);
}

/// Break: ring a draft's author, or never tell once it is ready.
#[test]
fn a_draft_s_author_gets_a_notice_and_the_message_once_it_is_ready() {
    let mut desk = Desk::open();
    desk.head().draft = true;
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("By hand");
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    let told = desk.look();
    assert_eq!(told.len(), 1);
    assert_eq!((told[0].notice, told[0].wake), (true, Wake::Ride));
    let commit = desk.work().head();
    let ready = conflict(&format!("https://github.com/{REPO}/commit/{commit}"));
    let draft = format!(
        "{}\nGitHub runs no `pull_request` check on it until then.",
        ready.text
    );
    assert_eq!(told[0].text, draft);
    for (is_draft, told) in [
        (true, vec![]),
        (false, vec![ready]),
        (true, vec![]),
        (false, vec![]),
    ] {
        desk.head().draft = is_draft;
        desk.news.hear(&event(Kind::PullRequest, Some(9), None));
        assert_eq!(desk.look(), told);
    }
}

/// Breaks: tell while the block stands; forget the conflict that nobody heard of; read the blocks again only with the next
/// look at every request; tell a conflict that was mended before the block ended; or leave one
/// that was told before the block opened as told.
#[test]
fn a_conflict_of_a_blocked_request_is_told_once_the_block_has_ended() {
    let mut desk = Desk::open();
    let by = URL.replace("/9", "/11");
    let writes = |desk: &Desk, body: Body| {
        let written =
            desk.tasks
                .append("T-0001", &session("local_team-lead"), body, None);
        written.expect("a write");
    };
    writes(
        &desk,
        blocker("B1", &format!("{URL} waits on its outside author.")).into(),
    );
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    assert_eq!(desk.look(), []);
    assert_eq!(desk.files(), Some(&[FILE.to_owned()][..]));
    assert_eq!(desk.duty.every(now()), Duration::from_secs(3_600));
    writes(&desk, resolved("B1").into());
    let told = [conflict(&format!("{by} merged"))];
    assert_eq!(desk.look(), told);
    assert_eq!(desk.look(), []);

    writes(&desk, blocker("B2", &format!("{URL} waits again.")).into());
    assert_eq!(desk.look(), []);
    assert!(
        desk.told
            .of(&pull(9))
            .is_some_and(|conflict| conflict.untold)
    );
    writes(&desk, resolved("B2").into());
    assert_eq!(desk.look(), told, "it stands after the second wait too");

    writes(
        &desk,
        blocker("B3", &format!("{URL} waits once more.")).into(),
    );
    desk.put(FILE, "both\ntwo\n");
    desk.pushes();
    assert_eq!(desk.look(), []);
    desk.put(FILE, "the base again\ntwo\n");
    desk.lands("The first line once more (#12)");
    assert_eq!(desk.look(), []);
    desk.put(FILE, "both again\ntwo\n");
    desk.pushes();
    writes(&desk, resolved("B3").into());
    assert_eq!(desk.look(), [], "it is mended");
}

/// Breaks: tell the author who was just told that somebody else goes on; or tell nobody once the request is taken.
#[test]
fn a_conflict_of_a_request_that_was_let_go_is_told_to_who_takes_it() {
    let mut desk = Desk::open();
    let writes = |desk: &Desk, body: Body| {
        let written = desk.tasks.append("T-0001", &session(AUTHOR), body, None);
        written.expect("a write");
    };
    let LetGo { taken, row, left } = LetGo::new();
    for body in [taken.clone().into(), row.into(), left.into()] {
        writes(&desk, body);
    }
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    assert_eq!(desk.look(), []);
    assert_eq!(desk.files(), Some(&[FILE.to_owned()][..]));
    writes(&desk, taken.into());
    let by = URL.replace("/9", "/11");
    assert_eq!(desk.look(), [conflict(&format!("{by} merged"))]);
}

/// Break: take a failure of git for a conflict, or forget what was not looked at.
#[test]
fn a_fetch_that_fails_is_no_conflict_and_is_tried_again() {
    let mut desk = Desk::open();
    assert!(desk.duty.every(now()) > Duration::from_secs(3_600));
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    let (origin, away) = (desk.origin(), desk.origin().with_extension("away"));
    fs::rename(&origin, &away).expect("the origin goes");
    assert_eq!(desk.look(), []);
    assert_eq!(desk.files(), None);
    assert_eq!(desk.duty.every(now()), Duration::from_secs(300));
    fs::rename(&away, &origin).expect("the origin is back");
    assert_eq!(desk.look().len(), 1);
}

/// Breaks: let a deleted base fail the fetch of all; or ask GitHub no more of a request whose base is deleted.
#[test]
fn a_request_whose_base_is_deleted_holds_up_no_other() {
    let mut desk = Desk::open();
    let beside = URL.replace("/9", "/10");
    let stacked = Head {
        base: "next".to_owned(),
        ..desk.head().clone()
    };
    desk.work()
        .run(&["push", "-q", "origin", "HEAD:refs/heads/next"]);
    let request = desk.head().sha.clone();
    desk.work().run(&[
        "push",
        "-q",
        "origin",
        &format!("{request}:refs/pull/10/head"),
    ]);
    desk.links(10, stacked.clone());
    assert_eq!(desk.look(), []);
    desk.work()
        .run(&["push", "-q", "origin", ":refs/heads/next"]);
    let moved = Head {
        base: "main".to_owned(),
        ..stacked
    };
    desk.stands(beside, moved);
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    assert_eq!(desk.look().len(), 1, "the other request's conflict");
    assert_eq!(
        desk.look().len(),
        1,
        "its own, with the base that GitHub gave it"
    );
}

/// Breaks: count a failed look as none, and the duty turns without a pause; wait the same each time; or wait longer after
/// a try that an event brought on, and a short failure with many events is waited out for hours.
#[test]
fn what_does_not_read_is_tried_again_after_a_longer_wait_each_time() {
    let minutes = |n: u64| Duration::from_secs(60 * n);
    let mut desk = Desk::open();
    assert_eq!(desk.duty.every(now()), minutes(360));
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    let (there, away) = (desk.origin(), desk.origin().with_extension("away"));
    fs::rename(&there, &away).expect("the origin is away");
    let mut at = now();
    for wait in [5, 10, 20, 40, 80] {
        assert_eq!(desk.look_at(at), []);
        assert_eq!(desk.duty.every(at), minutes(wait));
        at += minutes(1);
        assert_eq!(desk.look_at(at), []);
        assert_eq!(desk.duty.every(at), minutes(wait));
        at += minutes(wait);
    }
    fs::rename(&away, &there).expect("the origin is back");
    assert_eq!(desk.look_at(at).len(), 1);
    assert!(desk.duty.every(at) > minutes(160));

    let github = Arc::get_mut(&mut desk.duty.github).expect("no pass runs");
    github.failing.insert(Batch::Heads);
    desk.told = ConflictsTold::default();
    for wait in [5, 10, 20, 40, 80, 160, 320, 360, 360] {
        let failed = desk.duty.pass(&mut desk.told, at);
        failed.expect_err("GitHub does not answer");
        assert_eq!(desk.duty.every(at), minutes(wait));
        at += minutes(wait);
    }
}

/// Break: leave the room as it was once the conflict is gone, or name the member by its session.
#[test]
fn the_room_hears_who_mends_a_conflict_and_when_it_is_gone() {
    let mut desk = Desk::open();
    let by = |desk: &mut Desk| {
        let head = desk.head().sha.clone();
        desk.room.mended_by(&pull(9), &head)
    };
    assert_eq!(by(&mut desk), None);
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    desk.look();
    assert_eq!(by(&mut desk).as_deref(), Some("dry-developer"));
    desk.put(FILE, "both\ntwo\n");
    desk.pushes();
    desk.look();
    assert_eq!(by(&mut desk), None);
}

/// Break: say who mends every conflict that is kept, that of a head nobody tried too.
#[test]
fn a_head_nobody_tried_has_no_conflict_yet() {
    let mut desk = Desk::open();
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    desk.look();
    desk.put(FILE, "both\ntwo\n");
    desk.work().commit_paths(&["."], "Not at the origin yet");
    let head = desk.work().head();
    desk.head().sha.clone_from(&commit_id(&head));
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    desk.look();
    assert!(
        desk.files().is_some(),
        "the last conflict is kept until the next try"
    );
    assert_eq!(
        desk.room
            .mended_by(&pull(9), &head.parse().expect("a commit")),
        None
    );
}

/// Request 10 stands on request 9 and changes its line again; 11 changes the same line of the base, 12 another file.
/// Break: name a request that conflicts already or merges all the same, or try a squash as a merge commit.
#[test]
fn a_merge_says_which_open_requests_it_gives_a_conflict() {
    let mut desk = Desk::open();
    let request = desk.head().clone();
    for (n, from, file, text) in [
        (10, request.sha.as_str(), FILE, "the request, again\ntwo\n"),
        (11, "origin/main", FILE, "another\ntwo\n"),
        (12, "origin/main", "b.txt", "beside it\n"),
    ] {
        let work = desk.work();
        work.run(&["checkout", "-q", "--detach", from]);
        desk.put(file, text);
        desk.work().commit_paths(&["."], "Another request");
        work.run(&["push", "-q", "origin", &format!("HEAD:refs/pull/{n}/head")]);
        let sha = work.head();
        desk.links(
            n,
            Head {
                sha: commit_id(&sha),
                ..request.clone()
            },
        );
    }
    assert_eq!(desk.look(), []);
    assert_eq!(desk.given(9, MergeMethod::Squash), [10, 11]);
    assert_eq!(desk.given(9, MergeMethod::Merge), [11]);
    assert_eq!(desk.given(12, MergeMethod::Squash), [0; 0]);
    desk.work()
        .run(&["checkout", "-q", "--detach", "origin/main"]);
    desk.put(FILE, "the request\ntwo\n");
    desk.lands("The same line (#13)");
    desk.look();
    assert_eq!(
        desk.given(9, MergeMethod::Squash),
        [0; 0],
        "10 and 11 conflict already"
    );
}

/// Break: take what a pass found for told, whether or not its messages went out.
#[test]
fn a_conflict_whose_message_did_not_go_out_is_told_at_the_next_pass() {
    let mut desk = Desk::open();
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    let before = desk.told.clone();
    let told = desk.look();
    assert_eq!(told.len(), 1);
    desk.told = before;
    assert_eq!(desk.look(), told);
}

/// Break: follow a request whose branch is another's, or one somebody else opened.
#[test]
fn a_request_strangers_can_push_to_is_left_out() {
    let changes: [fn(&mut Head); 3] = [
        |head| head.fork = true,
        |head| head.author = Login::from("cy"),
        |head| head.state = PrState::Closed,
    ];
    for change in changes {
        let mut desk = Desk::open();
        change(desk.head());
        desk.news.hear(&event(Kind::PullRequest, Some(9), None));
        desk.put(FILE, "the base\ntwo\n");
        desk.lands("The first line (#11)");
        assert_eq!(desk.look(), []);
        assert_eq!(desk.told, ConflictsTold::default());
    }
}

/// Break: ring for each push of a repository.
#[test]
fn a_push_to_a_followed_base_alone_brings_a_look() {
    let desk = Desk::open();
    let mut news = desk.duty.news().expect("the news").expect("a bell");
    news.wait().expect("the ring of the first push");
    desk.news.hear(&event(Kind::Push, None, Some("main")));
    news.wait().expect("a ring");
    desk.news.hear(&event(Kind::Push, None, Some("another")));
    desk.news.hear(&event(Kind::Push, None, None));
    drop(desk);
    assert!(news.wait().is_err(), "nothing rang");
}

/// Break: write the names as git gives them, or all of them.
#[test]
fn the_message_names_ten_files_one_line_each() {
    let mut desk = Desk::open();
    let write = |desk: &Desk, text: &str| {
        for n in 10..22 {
            desk.put(&format!("{n}\n\u{202e}not a line"), text);
        }
    };
    write(&desk, "the request\n");
    desk.pushes();
    write(&desk, "the base\n");
    desk.lands("Twelve files (#11)");
    let told = desk.look();
    let lines: Vec<&str> = told[0].text.lines().skip(1).collect();
    assert_eq!(lines.len(), 11, "{lines:?}");
    assert_eq!(
        (lines[0], lines[10]),
        ("- 10?⟨U+202E⟩not a line", "- and 2 more")
    );
}

/// Break: keep every head once fetched.
#[test]
fn a_request_no_longer_followed_leaves_the_copy() {
    let mut desk = Desk::open();
    let copy = desk
        .tasks
        .suite()
        .root()
        .join(format!("mirrors/{REPO}.git"));
    let refs = |copy: &Path| copy.run(&["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs(&copy), "refs/heads/main\nrefs/requests/9");
    desk.head().base = "next".to_owned();
    desk.work()
        .run(&["push", "-q", "origin", "HEAD:refs/heads/next"]);
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    desk.look();
    assert_eq!(refs(&copy), "refs/heads/next\nrefs/requests/9");
}

/// Breaks: fail the pass for one account whose limit is used up; take its request for one that is not ours; or ask
/// about it again only at the next whole look.
#[test]
fn a_paused_accounts_request_is_looked_at_once_its_limit_is_back() {
    let mut desk = Desk::open();
    let elsewhere = "https://github.com/elsewhere/shop/pull/3";
    let linked = PrLinked {
        url: elsewhere
            .parse::<PullRequestRef>()
            .expect("a pull request")
            .into(),
        author: String::new(),
    };
    desk.tasks
        .append("T-0001", &session(AUTHOR), linked.into(), None)
        .expect("another request");
    let head = desk.head().clone();
    desk.stands(elsewhere.to_owned(), head);
    let github = Arc::get_mut(&mut desk.duty.github).expect("no pass runs");
    github.paused.insert("ada".to_owned());
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    desk.look();
    assert!(
        desk.told.0.contains_key(&pull(9)),
        "it stands as it was told"
    );
    assert!(
        desk.told
            .0
            .contains_key(&elsewhere.parse().expect("a pull request")),
        "the other account's request is read"
    );
    assert_eq!(
        desk.duty.next(now()),
        Some(now() + Duration::from_secs(300))
    );
    let github = Arc::get_mut(&mut desk.duty.github).expect("no pass runs");
    github.paused.clear();
    github.head_states.get_mut(URL).expect("the request").state = PrState::Merged;
    desk.look();
    assert!(
        !desk.told.0.contains_key(&pull(9)),
        "it is asked about without an event"
    );
}

/// git brings a request's head and base also where GitHub does not tell of it. Breaks: pass over it when the conflicts are
/// told, and its author never hears; or take it out of those the room knows.
#[test]
fn a_conflict_of_a_paused_accounts_request_is_told_and_known() {
    let mut desk = Desk::open();
    let github = Arc::get_mut(&mut desk.duty.github).expect("no pass runs");
    github.paused.insert("ada".to_owned());
    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    desk.put(FILE, "the base\ntwo\n");
    desk.lands("The first line (#11)");
    let by = URL.replace("/9", "/11");
    assert_eq!(desk.look(), [conflict(&format!("{by} merged"))]);
    let head = desk.head().sha.clone();
    assert!(desk.room.mended_by(&pull(9), &head).is_some());

    desk.news.hear(&event(Kind::PullRequest, Some(9), None));
    assert_eq!(desk.look(), []);
    assert!(desk.room.mended_by(&pull(9), &head).is_some(), "it stands");
}
