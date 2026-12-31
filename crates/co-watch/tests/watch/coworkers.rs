//! Coworkers' requests: when a team lead is asked for the comment, and a comment that a stop left open.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::Ordering,
    },
    time::Duration,
};

use co_core::{
    Became,
    Body,
    Decision,
    GoesOut,
    Judged,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PrCoworkers,
    PrOutside,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    ReplyBegun,
    ReviewEnded,
    ReviewOwed,
    Sha,
    StaffLimits,
    Tags,
    Verdict,
    WATCHER,
    Whole as _,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        app,
        head_by,
    },
    movers::none_carried,
    settings::settings,
    tasks::{
        HEAD,
        URL,
        found,
        pull,
        session,
        verdict_of,
    },
};
use co_github::{
    Activity,
    Association,
    AtLine,
    GitHub as _,
    GitHubReview,
    Login,
    Note,
    ReviewState,
    Spoken,
};
use co_store::{
    store::{
        Store,
        Writer,
    },
    task::{
        NoCarry,
        Task,
        Tasks as _,
    },
};
use co_watch::{
    coworkers::{
        CoworkerNews,
        Coworkers,
        CoworkersTold,
        Looked,
        Reply,
        Replying,
    },
    duty::{
        Duty as _,
        Tell,
    },
    hook::TaskSettles,
};
use jiff::Timestamp;

use crate::duties::Desk;

const LEAD: &str = "local_team-lead";
/// A commit that the coworker pushed after a review.
const PUSHED: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// Writes the end of a review into the tasks.
pub(crate) struct Ends(pub(crate) Arc<Store>);

impl TaskSettles for Ends {
    fn settled(
        &self,
        _: &Task,
        (pr, _): (&PullRequestRef, &Sha),
        _: PrState,
    ) -> Result<(), Refusal> {
        Err(Refusal::new(format!(
            "the duty does not tell that {pr} merged"
        )))
    }

    fn reviewed(&self, task: &Task, pr: &PullRequestRef) -> Result<(), Refusal> {
        let ended = ReviewEnded {
            url: pr.clone(),
            head: task.goes_on(pr).unwrap().clone(),
        };
        let (watcher, set) = (session(WATCHER), settings(StaffLimits::default()).now());
        let write = self.0.write(|write| {
            let writer = Writer {
                session: &watcher,
                routing: &set.config.routing,
                carry: &mut NoCarry,
            };
            write.append(&task.id, ended.clone().into(), writer, None)
        });
        write.map_err(Refusal::of).map(drop)
    }
}

/// A coworker's request on the staffed task, and the duty over it.
struct Watched {
    desk: Desk,
    github: Arc<FakeGitHub>,
    duty: Coworkers<FakeGitHub>,
    told: CoworkersTold,
}

impl Watched {
    /// Where the people of the repository wrote `notes` on it.
    fn with(notes: Vec<Note>) -> Watched {
        let desk = Desk::new();
        let mut github = FakeGitHub::new();
        github
            .head_states
            .insert(URL.to_owned(), head_by("bo", HEAD));
        github.add(URL, HEAD, &["a.txt"]);
        let wrote = Activity {
            pushed: None,
            notes: notes.clone(),
            opener: Login::from("bo"),
        };
        github.activities.insert(URL.to_owned(), wrote);
        *github.conversations.lock().whole() = BTreeMap::from([(URL.to_owned(), notes)]);
        Watched::over(desk, github)
    }

    /// The same over what `github` tells.
    fn over(desk: Desk, github: FakeGitHub) -> Watched {
        let github = Arc::new(github);
        let duty = Watched::duty(&desk, &github);
        let watched = Watched {
            desk,
            github,
            duty,
            told: CoworkersTold::default(),
        };
        let outside = PrOutside {
            url: pull(URL),
            author: "bo".to_owned(),
        };
        watched.writes(WATCHER, outside);
        watched.writes(WATCHER, PrCoworkers { url: pull(URL) });
        watched
    }

    fn duty(desk: &Desk, github: &Arc<FakeGitHub>) -> Coworkers<FakeGitHub> {
        let set = settings(StaffLimits::default());
        Coworkers {
            staff: Arc::clone(&desk.staff),
            sends: desk.duties.sends.clone(),
            github: Arc::clone(github),
            replying: Arc::new(Replying {
                store: Arc::clone(&desk.store),
                acting: Some(Arc::clone(github) as Arc<_>),
                settings: set.clone(),
            }),
            build: set.now().build.clone(),
            carry: desk.carry(github),
            turns: none_carried(),
            records: Arc::new(Ends(Arc::clone(&desk.store))),
            news: CoworkerNews::of(Arc::clone(&desk.room)),
            looked: Looked::default(),
        }
    }

    fn task(&self) -> Task {
        self.desk.store.load("T-0001").unwrap()
    }

    fn writes(&self, member: &str, body: impl Into<Body>) {
        let tasks = &self.desk.tasks;
        tasks
            .append("T-0001", &session(member), body.into(), None)
            .unwrap();
    }

    /// The auditor asks for these changes, each with whether it goes out.
    fn finds(&self, findings: &[(&str, GoesOut)]) {
        let findings = findings.iter().map(|(text, goes_out)| Tags {
            text: (*text).to_owned(),
            goes_out: Some(*goes_out),
            ..found()
        });
        let verdict = Verdict {
            findings: findings.collect(),
            ..verdict_of("security-auditor", Decision::Changes)
        };
        self.writes("local_security-auditor", verdict);
    }

    /// When the last verdict was given, and `minutes` after it.
    fn after(&self, minutes: u64) -> Timestamp {
        let task = self.task();
        let at = task.verdicts().next_back().unwrap().at;
        Timestamp::from(at) + Duration::from_secs(minutes * 60)
    }

    fn pass(&mut self, now: Timestamp) -> Vec<Tell> {
        self.duty.pass(&mut self.told, now).unwrap()
    }

    /// The one ask of a pass at `now`.
    fn ask(&mut self, now: Timestamp) -> String {
        let tells = self.pass(now);
        let [tell] = &tells[..] else {
            panic!("{tells:?}");
        };
        assert_eq!(tell.address, LEAD);
        tell.text.clone()
    }
}

fn wrote(n: u32, author: &str, text: &str) -> Note {
    Note {
        author: Login::from(author),
        at: format!("2026-12-17T10:{n:02}:00+00:00").parse().unwrap(),
        edited: None,
        url: format!("{URL}#issuecomment-{n}"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: text.to_owned(),
    }
}

/// Breaks: ask the lead before the round is over; not ask at all; put into the ask the words of what stays with us; ask twice for the
/// same; keep on asking for what has its end; or drop what was found once the request merged.
#[test]
fn a_lead_is_asked_once_a_round_is_over_and_told_what_stays_with_us() {
    let mut watched = Watched::with(Vec::new());
    watched.finds(&[
        ("The door opens to anyone.", GoesOut::Yes),
        ("The key stands in the log.", GoesOut::Keys),
    ]);
    assert_eq!(watched.pass(watched.after(1)), []);
    let over = watched.after(16);
    assert!(watched.duty.next(over).unwrap() <= over);

    let ask = watched.ask(over);
    assert!(
        ask.contains("Findings to read: 1. No longer asked for: 0."),
        "{ask}"
    );
    assert!(
        ask.contains(&format!("`co pr reply {URL} --send`")),
        "{ask}"
    );
    assert!(
        ask.contains("- security-auditor 2, `a.txt:3`: `keys`"),
        "{ask}"
    );
    assert!(!ask.contains("The key stands in the log."), "{ask}");
    assert_eq!(watched.pass(over), []);
    // A daemon that starts anew has read nothing, and knows its asks.
    watched.duty = Watched::duty(&watched.desk, &watched.github);
    assert_eq!(watched.pass(over), []);

    let owed = watched.task().owed(&pull(URL), &[]);
    let [first, second] = [0, 1].map(|at| owed[at].item.clone());
    let ends = |item, end| OwedEnded {
        url: pull(URL),
        item,
        end,
    };
    watched.writes(
        LEAD,
        ends(first, OwedEnd::Sent(format!("{URL}#issuecomment-9"))),
    );
    let left = watched.ask(over);
    assert!(left.contains("Findings to read: 0."), "{left}");
    watched.writes(
        LEAD,
        ends(second, OwedEnd::Kept("told in a call".to_owned())),
    );
    assert_eq!(watched.pass(over), []);

    // A merge ends no review: its author reads what was found all the same.
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    watched.desk.tasks.clock().set(watched.after(20));
    watched.writes(LEAD, merged);
    watched.finds(&[("It shuts too late.", GoesOut::Yes)]);
    let ask = watched.ask(watched.after(16));
    assert!(ask.contains("for a next change of theirs"), "{ask}");
    let owed = watched.task().owed(&pull(URL), &[]).remove(0).item;
    watched.writes(
        LEAD,
        ends(owed, OwedEnd::Sent(format!("{URL}#issuecomment-10"))),
    );
    assert_eq!(watched.pass(watched.after(17)), []);
}

/// Break: take a request that GitHub did not give for one that closed, and its author waits an hour more.
#[test]
fn a_request_that_github_did_not_give_is_looked_at_again_soon() {
    let mut watched = Watched::over(Desk::new(), FakeGitHub::new());
    let now: Timestamp = "2026-12-17T12:00:00Z".parse().unwrap();
    assert_eq!(watched.pass(now), []);
    let again = watched.duty.next(now).unwrap();
    assert!(again <= now + Duration::from_secs(60), "{again}");
}

/// Breaks: leave a coworker's word unasked; take the owner's word or ours for one; or ask for a word that our own comment behind it
/// answered before the company looked.
#[test]
fn a_coworkers_word_waits_for_its_answer() {
    let ours = Note {
        author: app(),
        bot: true,
        member: false,
        ..wrote(2, "ours", "It is made for that.")
    };
    let mut answered =
        Watched::with(vec![wrote(1, "bo", "Shall we reuse the lock?"), ours]);
    let now: Timestamp = "2026-12-17T12:00:00Z".parse().unwrap();
    assert_eq!(answered.pass(now), []);
    let answers = OwedEnd::Sent(format!("{URL}#issuecomment-2"));
    let task = answered.task();
    let word = Watched::with(vec![wrote(1, "bo", "Shall we reuse the lock?")]);
    let spoken = word.github.spoken(&pull(URL)).unwrap();
    let item = word.task().owed(&pull(URL), &spoken).remove(0).item;
    assert_eq!(task.owed_end(&pull(URL), &item), Some(&answers));

    let mut open = Watched::with(vec![wrote(1, "bo", "Shall we reuse the lock?")]);
    let ask = open.ask(now);
    assert!(
        ask.contains(&format!("* bo, {URL}#issuecomment-1")),
        "{ask}"
    );
    assert!(ask.contains("Their words without an answer: 1."), "{ask}");
}

/// Breaks: post a comment once more after a stop, or leave it owed though it is there; or keep what it was to tell from the author where it
/// is not.
#[test]
fn a_comment_that_a_stop_left_open_is_looked_for_and_never_posted_again() {
    for is_there in [true, false] {
        let mut watched = Watched::with(Vec::new());
        watched.finds(&[("The door opens to anyone.", GoesOut::Yes)]);
        let owed = watched.task().owed(&pull(URL), &[]);
        let reply = Reply {
            url: pull(URL),
            head: HEAD.parse().unwrap(),
            items: vec![owed[0].item.clone()],
            text: "The door opens to anyone.".to_owned(),
        };
        watched.github.is_silent.store(true, Ordering::SeqCst);
        let replying = Arc::clone(&watched.duty.replying);
        replying.post("T-0001", reply).unwrap_err();
        watched.github.is_silent.store(false, Ordering::SeqCst);
        if !is_there {
            watched.github.comments.lock().whole().clear();
        }
        let now = watched.after(16);
        let tells = watched.pass(now);
        assert_eq!(tells.len(), usize::from(!is_there), "{tells:?}");
        let task = watched.task();
        assert!(task.reply_begun(&pull(URL)).is_none());
        assert_eq!(task.owed(&pull(URL), &[]).is_empty(), is_there);
        let posted = watched.github.comments.lock().whole().len();
        assert_eq!(posted, usize::from(is_there));
    }
}

/// Breaks: post a second comment, end a word or ask the lead while nobody knows whether the first one is there.
#[test]
fn nothing_ends_and_nobody_is_asked_while_a_comment_is_not_found_yet() {
    let ours = Note {
        author: app(),
        bot: true,
        member: false,
        ..wrote(2, "ours", "It is made for that.")
    };
    let mut watched =
        Watched::with(vec![wrote(1, "bo", "Shall we reuse the lock?"), ours]);
    watched.finds(&[("The door opens to anyone.", GoesOut::Yes)]);
    let owed = watched.task().owed(&pull(URL), &[]);
    let begun = ReplyBegun {
        url: pull(URL),
        head: HEAD.parse().unwrap(),
        items: vec![owed[0].item.clone()],
        text: "The door opens to anyone.".to_owned(),
        newest: None,
    };
    watched.writes(WATCHER, begun);
    watched.duty.replying = Arc::new(Replying {
        store: Arc::clone(&watched.desk.store),
        acting: None,
        settings: settings(StaffLimits::default()),
    });
    let now = watched.after(16);
    let events = watched.task().events.len();
    assert_eq!(watched.pass(now), []);
    let task = watched.task();
    assert_eq!(task.events.len(), events);
    assert!(task.reply_begun(&pull(URL)).is_some());
    assert!(watched.duty.next(now).unwrap() <= now + Duration::from_secs(60));
}

/// Breaks: ask nobody for one that its author heard of off the request; or put into the ask its words, or into the count of what goes
/// out one that stays with us.
#[test]
fn a_finding_told_off_the_request_that_was_not_mended_is_named_by_its_place() {
    let kept = || OwedEnd::Kept("told in a call".to_owned());
    let posted = || OwedEnd::Sent(format!("{URL}#issuecomment-9"));
    for (goes_out, end, why) in [
        (GoesOut::Yes, kept(), "it stayed off the request before"),
        (GoesOut::Keys, kept(), "`keys`"),
        (GoesOut::Keys, posted(), "`keys`"),
    ] {
        let mut watched = Watched::with(Vec::new());
        watched.finds(&[("The key stands in the log.", goes_out)]);
        let ends = |end: OwedEnd| {
            let item = watched.task().owed(&pull(URL), &[]).remove(0).item;
            let url = pull(URL);
            watched.writes(LEAD, OwedEnded { url, item, end });
        };
        ends(end);
        let open = Verdict {
            sha: Some(PUSHED.parse().unwrap()),
            ..verdict_of("security-auditor", Decision::Changes)
        };
        watched.writes("local_security-auditor", open);
        let ask = watched.ask(watched.after(16));
        assert!(ask.contains("Findings to read: 0."), "{ask}");
        let line = format!("- security-auditor 1, `a.txt:3`, still open: {why}");
        assert!(ask.contains(&line), "{ask}");
        assert!(!ask.contains("The key stands"), "{ask}");
        let item = watched.task().owed(&pull(URL), &[]).remove(0).item;
        let (url, end) = (pull(URL), kept());
        watched.writes(LEAD, OwedEnded { url, item, end });
        assert!(watched.task().owed(&pull(URL), &[]).is_empty());
    }
}

/// Break: count only what was told on the request, and its author goes on mending what they heard of in a call; or put it into the
/// comment, where nobody may read of it.
#[test]
fn a_finding_told_apart_and_then_withdrawn_reaches_the_lead() {
    let mut watched = Watched::with(Vec::new());
    watched.finds(&[("The door opens to anyone.", GoesOut::Yes)]);
    let item = watched.task().owed(&pull(URL), &[]).remove(0).item;
    let OwedItem::Finding(raised) = item.clone() else {
        panic!("{item:?}");
    };
    let ended = OwedEnded {
        url: pull(URL),
        item,
        end: OwedEnd::Kept("told in a call".to_owned()),
    };
    watched.writes(LEAD, ended);
    assert!(watched.task().owed(&pull(URL), &[]).is_empty());
    let withdraws = Verdict {
        judged: vec![Judged {
            raised,
            became: Became::Withdrawn("I misread the line.".to_owned()),
        }],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    watched.writes("local_security-auditor", withdraws);
    let ask = watched.ask(watched.after(16));
    assert!(ask.contains("No longer asked for: 0."), "{ask}");
    let stays = "`a.txt:3`, no longer asked for: it stayed off the request before; where its author never heard of it, say just that in `kept`";
    assert!(ask.contains(stays), "{ask}");
}

/// Break: tell the lead that no draft holds it, and they tell its author another way what waits there for their `yes`.
#[test]
fn a_finding_of_which_nobody_said_whether_it_goes_out_stands_in_the_draft() {
    let mut watched = Watched::with(Vec::new());
    let unsaid = Tags {
        text: "The door opens to anyone.".to_owned(),
        goes_out: None,
        ..found()
    };
    let verdict = Verdict {
        findings: vec![unsaid],
        ..verdict_of("security-auditor", Decision::Changes)
    };
    watched.writes("local_security-auditor", verdict);
    let asks = |ask: &str, line: &str| {
        assert!(ask.contains("Findings to read: 0."), "{ask}");
        assert!(!ask.contains("These stay with us"), "{ask}");
        let (_, unsaid) = ask.split_once("`yes` in `stays`").expect(ask);
        assert!(unsaid.ends_with(line), "{ask}");
    };
    let ask = watched.ask(watched.after(16));
    asks(&ask, "\n- security-auditor 1, `a.txt:3`");

    let ended = OwedEnded {
        url: pull(URL),
        item: watched.task().owed(&pull(URL), &[]).remove(0).item,
        end: OwedEnd::Sent(format!("{URL}#issuecomment-9")),
    };
    watched.writes(LEAD, ended);
    let open = Verdict {
        sha: Some(PUSHED.parse().unwrap()),
        ..verdict_of("security-auditor", Decision::Changes)
    };
    watched.writes("local_security-auditor", open);
    let ask = watched.ask(watched.after(16));
    asks(&ask, "\n- security-auditor 1, `a.txt:3`, still open");
}

/// Break: pass over a finding that its reviewer found not mended, and its author waits for us while we wait for them.
#[test]
fn a_finding_that_was_not_mended_is_told_again() {
    let mut watched = Watched::with(Vec::new());
    watched.finds(&[("The door opens to anyone.", GoesOut::Yes)]);
    let sends = |watched: &Watched, n: u32| {
        let owed = watched.task().owed(&pull(URL), &[]);
        let [one] = &owed[..] else {
            panic!("{owed:?}");
        };
        let ended = OwedEnded {
            url: pull(URL),
            item: one.item.clone(),
            end: OwedEnd::Sent(format!("{URL}#issuecomment-{n}")),
        };
        watched.writes(LEAD, ended);
    };
    sends(&watched, 9);
    let open = |head: &str| Verdict {
        sha: Some(head.parse().unwrap()),
        ..verdict_of("security-auditor", Decision::Changes)
    };
    watched.writes("local_security-auditor", open(HEAD));
    assert!(
        watched.task().owed(&pull(URL), &[]).is_empty(),
        "the same commit"
    );
    watched.writes(
        "local_architect",
        Verdict {
            role: "architect".into(),
            ..open(PUSHED)
        },
    );
    assert!(
        watched.task().owed(&pull(URL), &[]).is_empty(),
        "another role"
    );
    watched.writes("local_security-auditor", open(PUSHED));
    let ask = watched.ask(watched.after(16));
    assert!(ask.contains("Findings to read: 1."), "{ask}");
    sends(&watched, 10);
    assert!(watched.task().owed(&pull(URL), &[]).is_empty());
}

/// Breaks: read a request that is over again though its author is owed nothing; or pass over what is found or written there later.
#[test]
fn a_request_that_is_over_is_read_again_only_for_its_own_news() {
    let mut watched = Watched::with(Vec::new());
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    let mut now: Timestamp = "2026-12-17T12:00:00Z".parse().unwrap();
    assert_eq!(watched.pass(now), []);
    watched.desk.tasks.clock().set(now);
    watched.writes(LEAD, merged);
    assert_eq!(watched.pass(now), []);
    watched.github.take_calls();
    for _ in 0..3 {
        now += Duration::from_secs(2 * 60 * 60);
        watched.writes(WATCHER, PrCoworkers { url: pull(URL) });
        assert_eq!(watched.pass(now), []);
    }
    let called = watched.github.take_calls();
    assert!(!called.contains_key("conversation"), "{called:?}");
    watched.finds(&[("It shuts too late.", GoesOut::Yes)]);
    let late = watched.after(16);
    assert!(watched.ask(late).contains("Findings to read: 1."));
}

/// Break: ask GitHub again at each change of a task for a request that it did not give.
#[test]
fn a_request_that_was_not_read_rests_until_its_time_or_its_news() {
    let mut watched = Watched::over(Desk::new(), FakeGitHub::new());
    let now: Timestamp = "2026-12-17T12:00:00Z".parse().unwrap();
    assert_eq!(watched.pass(now), []);
    watched.github.take_calls();
    watched.writes(
        "local_architect",
        verdict_of("architect", Decision::Approve),
    );
    assert_eq!(watched.pass(now + Duration::from_secs(10)), []);
    assert!(watched.github.take_calls().is_empty());
    assert_eq!(watched.pass(now + Duration::from_secs(61)), []);
    assert!(!watched.github.take_calls().is_empty());
}

/// Break: keep a request as looked at whose ask was never stored, and its lead hears of it an hour later.
#[test]
fn an_ask_that_was_not_kept_is_told_at_the_next_pass() {
    let mut watched = Watched::with(vec![wrote(1, "bo", "Shall we reuse the lock?")]);
    let now: Timestamp = "2026-12-17T12:00:00Z".parse().unwrap();
    let ask = watched.ask(now);
    watched.told = CoworkersTold::default();
    assert_eq!(watched.ask(now), ask);
}

/// Break: go by the time alone, and an answer below a coworker's line leaves their word owed.
#[test]
fn an_answer_in_the_thread_of_a_line_ends_the_word_there() {
    let line = |n: u32, author: Login, thread: u64| Spoken {
        review: Some(7),
        at_line: Some(AtLine {
            path: "a.txt".to_owned(),
            thread,
        }),
        note: Note {
            url: format!("{URL}#discussion_r{n}"),
            bot: author.is_app(),
            member: !author.is_app(),
            author,
            ..wrote(n, "bo", "a.txt:3: Why twice?")
        },
    };
    // The company looks before anybody writes.
    let first: Timestamp = "2026-12-17T09:00:00Z".parse().unwrap();
    for (thread, is_answered) in [(1, true), (2, false)] {
        let mut watched = Watched::with(Vec::new());
        assert_eq!(watched.pass(first), []);
        let lines = vec![line(1, Login::from("bo"), 1), line(3, app(), thread)];
        let mut github = FakeGitHub::new();
        github
            .head_states
            .insert(URL.to_owned(), head_by("bo", HEAD));
        github.inline.insert(URL.to_owned(), lines);
        let review = GitHubReview {
            commit: None,
            body: String::new(),
            state: ReviewState::Commented,
            author: "bo".to_owned(),
            association: Association::Owner,
            bot: false,
            id: 7,
            at: Some(wrote(1, "bo", "").at),
        };
        github.posted.insert(URL.to_owned(), vec![review]);
        watched.github = Arc::new(github);
        watched.duty = Watched::duty(&watched.desk, &watched.github);
        let tells = watched.pass("2026-12-17T12:00:00Z".parse().unwrap());
        assert_eq!(tells.is_empty(), is_answered, "{tells:?}");
    }
}

/// Breaks: end the review at the merge, and who has not read it yet is never asked; end it while a role has not spoken, or while its author
/// has something to read; or keep it open once all of that is there.
#[test]
fn a_merged_request_is_over_once_each_review_is_in_and_its_author_read_them() {
    let mut watched = Watched::with(Vec::new());
    let owed = ReviewOwed {
        url: pull(URL),
        head: HEAD.parse().unwrap(),
    };
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    watched.finds(&[("The door opens to anyone.", GoesOut::Yes)]);
    watched.writes(WATCHER, owed);
    watched.writes(WATCHER, merged);
    let ask = watched.ask(watched.after(16));
    assert!(ask.contains("for a next change of theirs"), "{ask}");
    let owed = watched.task().owed(&pull(URL), &[]).remove(0).item;
    let sent = OwedEnded {
        url: pull(URL),
        item: owed,
        end: OwedEnd::Sent(format!("{URL}#issuecomment-9")),
    };
    watched.writes(LEAD, sent);
    assert_eq!(watched.pass(watched.after(17)), []);
    let is_over = |watched: &Watched| watched.task().goes_on(&pull(URL)).is_none();
    assert!(!is_over(&watched), "nobody else has read it");

    for (member, role) in [
        ("local_peer", "developer"),
        ("local_architect", "architect"),
        (LEAD, "team-lead"),
    ] {
        assert!(!is_over(&watched), "{role} has not read it");
        let needed = ["developer", "architect", "team-lead"];
        let read = Verdict {
            required: needed.map(|role| vec![role.to_owned()]).into(),
            ..verdict_of(role, Decision::Approve)
        };
        watched.writes(member, read);
        watched.pass(watched.after(18));
    }
    assert!(is_over(&watched));
}
