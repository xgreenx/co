//! The merges the daemon makes by itself: whom their lines ring, what the managers get when they end, and their list.

use std::sync::Arc;

use co_core::{
    PullRequestRef,
    Repo,
    WATCHER,
};
use co_fixtures::github::nothing_before;
use co_github::{
    MergeMethod,
    Seen,
};
use co_messages::{
    button::Act,
    envelope::{
        AnsweredBy,
        Kind,
        MergeAsk,
        MessageId,
        Outgoing,
        SendRoute,
    },
    members::Reach,
    messages::{
        mailroom::Mailroom,
        record::{
            ByItself,
            Merge,
            Record,
            SelfMergeEnded,
            SelfMergeStarted,
            Sent,
            Settling,
        },
        self_merges::StartedMerge,
    },
    msg::self_merge::MergeEnd,
    queue::{
        Gate,
        SelfMergeSwitch,
        SelfMergeSwitchRoute,
        SelfMergesRoute,
    },
};
use co_store::roster::Directory;
use jiff::{
    SignedDuration,
    civil::Date,
};

use crate::{
    door::BOSS,
    resolve::{
        Desk,
        Fixed,
        LEAD,
        ME,
    },
};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn pull(number: u64) -> PullRequestRef {
    let repo: Repo = "ada/company".parse().expect("a repository");
    PullRequestRef { repo, number }
}

impl Desk {
    fn switches(&self, who: &'static str, to: SelfMergeSwitch) {
        Desk::ask::<SelfMergeSwitchRoute, _>(self.sending.clone(), who, &to)
            .expect("it switches");
    }

    /// My merge line to `to` for the request `number` at [`HEAD`].
    fn asks_merge(&self, to: &str, number: u64, by_itself: bool) -> MessageId {
        let line = Outgoing {
            address: to.to_owned(),
            text: format!("Merge {}.", pull(number)),
            kind: Kind::Ask(AnsweredBy::Merge(MergeAsk {
                pr: pull(number),
                sha: HEAD.to_owned(),
                tested_on: COMMIT.to_owned(),
                joint: false,
                unnamed: None,
                by_itself: by_itself.then(|| ByItself { after: Vec::new() }),
            })),
            no_deadline: false,
            about: None,
        };
        Desk::ask::<SendRoute, _>(self.sending.clone(), ME, &line)
            .expect("a merge line")
            .id
    }

    /// GitHub shows the request `number` merged at `head`.
    fn sees_merged(&self, number: u64, head: &str) {
        let merge = Merge {
            head: head.to_owned(),
            commit: COMMIT.to_owned(),
        };
        self.room
            .settle(&pull(number), self.at(), Settling::Merged(Some(merge)))
            .expect("a settle");
    }

    /// The daemon starts the merge of the request `number` now.
    fn starts(&self, number: u64) {
        let start = SelfMergeStarted {
            line: self.asks_merge("manager", number, true),
            at: self.at(),
            act: Act::Merge {
                pr: pull(number),
                head: HEAD.parse().expect("a commit"),
                base: "main".to_owned(),
                how: MergeMethod::Squash,
                approves: false,
            },
            approved: vec!["developer ann".to_owned(), "team-lead bo".to_owned()],
            before: nothing_before(self.at()),
        };
        self.room
            .add(vec![Record::SelfMergeStarted(start)])
            .expect("a start");
    }

    fn ends(&self, number: u64, seen: Seen) {
        let ended = SelfMergeEnded {
            pr: pull(number),
            at: self.at(),
            seen,
            again: false,
        };
        self.room
            .add(vec![Record::SelfMergeEnded(ended)])
            .expect("an end");
    }

    /// The manager leaves the staff.
    fn loses_its_manager(&mut self) {
        let mut directory =
            Directory::clone(&self.sending.staff.reach().expect("the staff").directory);
        directory.roles.remove("manager");
        self.sending.staff = Arc::new(Fixed(Reach {
            directory: Arc::new(directory),
        }));
    }

    /// The list from `since` on, each merge as it prints.
    fn list(&self, since: Option<Date>) -> Vec<String> {
        let merges = Desk::ask::<SelfMergesRoute, _>(self.sending.clone(), ME, &since)
            .expect("the list");
        merges.iter().map(StartedMerge::to_string).collect()
    }
}

/// Breaks: ring the managers for a line the daemon merges, or hold their turn for it; or keep one quiet that no manager
/// merges, that does not say so, or whose merge at that head was refused.
#[test]
fn a_line_that_merges_by_itself_rings_no_manager_while_it_is_on() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the ask gate");
    let rings = |to: &str, number: u64, by_itself: bool| {
        let id = desk.asks_merge(to, number, by_itself);
        let gates = desk.room.read(|mailroom| mailroom.gates(id));
        (desk.room.logged(id).prompts(), gates)
    };
    assert_eq!(rings("manager", 1, true), (true, true), "it is off");
    desk.switches(BOSS, SelfMergeSwitch::On);
    assert_eq!(rings("manager", 2, true), (false, false));
    assert_eq!(
        rings("manager", 3, false),
        (true, true),
        "it does not say so"
    );
    assert_eq!(
        rings(LEAD, 4, true),
        (true, true),
        "a member who is no manager"
    );
    desk.starts(5);
    let why = "GitHub refused it".to_owned();
    desk.ends(5, Seen::NotDone { why });
    desk.wind(SignedDuration::from_hours(1));
    assert_eq!(
        rings("manager", 5, true),
        (true, true),
        "nothing starts that head again"
    );
}

/// Breaks: leave the lines out at the stop, tell them in a message that waits, or name one that merged or one that rang
/// the managers.
#[test]
fn whoever_turns_it_off_leaves_the_managers_the_open_lines() {
    let desk = Desk::new();
    let told = || -> Vec<Sent> {
        let is_told = |sent: &&Sent| sent.sender == WATCHER;
        let told = |mailroom: &Mailroom| {
            mailroom
                .inbox(BOSS)
                .unread()
                .filter(is_told)
                .cloned()
                .collect()
        };
        desk.room.read(told)
    };
    desk.switches(BOSS, SelfMergeSwitch::On);
    desk.switches(ME, SelfMergeSwitch::Off);
    assert_eq!(told(), [], "no line is open");

    desk.switches(BOSS, SelfMergeSwitch::On);
    let open = desk.asks_merge("manager", 2, true);
    desk.asks_merge("manager", 3, false);
    desk.asks_merge("manager", 4, true);
    desk.asks_merge(LEAD, 5, true);
    desk.sees_merged(4, HEAD);
    let before = told().len();
    desk.switches(ME, SelfMergeSwitch::Off);
    let told = told();
    let [off] = &told[before..] else {
        panic!("one message: {told:?}");
    };
    let list = format!(
        "These merge lines wait on you:\n- {} at {HEAD}, by {open}",
        pull(2)
    );
    assert!(off.prompts() && off.text.ends_with(&list), "{}", off.text);
}

/// Break: refuse the stop where there is nobody to tell.
#[test]
fn it_turns_off_where_the_staff_has_no_manager() {
    let mut desk = Desk::new();
    desk.switches(BOSS, SelfMergeSwitch::On);
    desk.asks_merge("manager", 2, true);
    desk.starts(3);
    desk.loses_its_manager();
    desk.switches(ME, SelfMergeSwitch::Off);
    let ended = |mailroom: &Mailroom| mailroom.open_self_merges().next().is_none();
    let done = Seen::Done {
        link: None,
        by: None,
    };
    let end = desk
        .sending
        .self_merge_ended(&pull(3), done, MergeEnd::Merged);
    assert_eq!(
        (end, desk.room.read(ended)),
        (Ok(()), true),
        "an end is written down as well"
    );
}

/// Breaks: take the commit of a merge at another head, or say that nobody can tell once it is there; leave out one that did not end; or read the whole log each time.
#[test]
fn the_list_tells_how_each_merge_of_the_last_days_ended() {
    let desk = Desk::new();
    let day =
        |desk: &Desk| -> Date { desk.at().to_string()[..10].parse().expect("a day") };
    let first = day(&desk);
    let done = |by: &str| Seen::Done {
        link: None,
        by: Some(by.to_owned()),
    };
    desk.starts(1);
    desk.ends(1, done("a-merger"));
    desk.sees_merged(1, "another");
    desk.wind(SignedDuration::from_hours(24 * 8));
    desk.starts(2);
    desk.ends(2, done("a-merger"));
    desk.sees_merged(2, HEAD);
    desk.starts(3);
    let why = "GitHub refused it".to_owned();
    desk.ends(3, Seen::NotDone { why });
    desk.starts(4);
    desk.starts(5);
    let why = "GitHub did not answer".to_owned();
    desk.ends(5, Seen::Unknown { why, until: None });
    desk.sees_merged(5, HEAD);

    let line = |number: u64, end: &str| {
        let pr = pull(number);
        format!("{pr} at {HEAD}: {end}; approved by developer ann, team-lead bo")
    };
    let lately = [
        line(2, &format!("merged as {COMMIT} by a-merger")),
        line(3, "not merged (GitHub refused it)"),
        line(4, "started, its end is not known yet"),
        line(5, &format!("merged as {COMMIT}")),
    ];
    assert_eq!(desk.list(None), lately);
    assert_eq!(desk.list(Some(day(&desk))), lately);
    let all = desk.list(Some(first));
    assert_eq!((all.len(), &all[0]), (5, &line(1, "merged by a-merger")));
}
