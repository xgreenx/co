//! The watches duty: what is told of a watch, and when.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Condvar,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Build,
    Clock as _,
    Command,
    CommandRunner,
    Done,
    Env,
    MANAGER,
    RunError,
    System,
    TEAM_LEAD,
};
use co_fixtures::{
    Program as _,
    logs::Warnings,
    settings::{
        off,
        settings,
    },
    staff,
};
use co_messages::messages::record::Sent;
use co_store::roster::Change;
use co_sys::Used;
use co_watch::{
    duty::{
        Duty,
        Passed,
        Tell,
    },
    tried::Failing,
    watches::{
        Watch,
        Watches,
        WatchesTold,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::duties::{
    DEVELOPER,
    Desk,
};

/// A watch at one minute that prints what the file `site` holds, and fails without it.
const SITE: &str = "[[watch]]\nname = \"site\"\nrun = \"show\"\nargs = [\"site\"]\nevery = \"1m\"\npatience = \"3m\"\nto = \"manager\"\n";
/// A research of a role of the desk's staff.
const RESEARCH: &str = "developer/research/T-0001/Site";
/// The one lead of the desk's staff.
const LEAD: &str = "local_team-lead";
const NOON: &str = "2026-12-08T12:00:00Z";

/// A main checkout whose program `show` prints a file, and what the duty over it remembers.
struct Bench {
    main: TempDir,
    rows: String,
    told: WatchesTold,
    failing: Failing,
    /// The messages that the duty tells by.
    desk: Desk,
}

impl Bench {
    fn new(rows: &str) -> Bench {
        let main = tempfile::tempdir().expect("a checkout");
        let programs = main.path().join("build/checks");
        fs::create_dir_all(&programs).expect("its folder");
        let show = programs.join("show");
        show.script("#!/bin/sh\nexec /bin/cat \"$1\"\n")
            .expect("a program");
        Bench {
            main,
            rows: rows.to_owned(),
            told: WatchesTold::default(),
            failing: Failing::default(),
            desk: Desk::new(),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.main.path().join(name)
    }

    fn duty<R>(&self, runner: R) -> Watches<R> {
        let watches = watches(self.main.path(), &self.rows).expect("the watches");
        let main = self.main.path().to_owned();
        let sends = self.desk.duties.sends.clone();
        Watches::new(watches, main, runner, Env::current(), sends)
    }

    /// The messages that a turn of the duty sends `minute` minutes after noon, while `site` holds `text`.
    fn sent_at(&self, minute: i64, text: &str) -> Vec<Sent> {
        fs::write(self.at("site"), text).expect("the site");
        self.desk
            .now
            .set(noon() + SignedDuration::from_mins(minute));
        match self.desk.duties.turn(&mut self.duty(System::default())) {
            Passed::Told(ids) => {
                let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
                sent.collect()
            }
            other => panic!("the turn did not run: {other:?}"),
        }
    }

    /// The researches that a free member is called to.
    fn calls(&self) -> Vec<String> {
        let waiting = self.desk.room.read(|mailroom| mailroom.unrun_research());
        waiting.iter().map(|one| one.action.to_string()).collect()
    }

    /// What is told `minute` minutes after noon, by a daemon that just began, while `site` holds `text`; nothing holds a site
    /// that can't be read.
    fn told_at(&mut self, minute: i64, text: Option<&str>) -> Vec<Tell> {
        let site = self.at("site");
        match text {
            Some(text) => fs::write(site, text).expect("the site"),
            None => fs::remove_file(site).unwrap_or_default(),
        }
        let now = noon() + SignedDuration::from_mins(minute);
        let mut duty = self.duty(System::default());
        let mut tells = duty.pass(&mut self.told, now).expect("a pass");
        tells.extend(self.failing.after(MANAGER, duty.tried(), now));
        tells
    }
}

fn noon() -> Timestamp {
    NOON.parse().expect("a time")
}

fn watches(main: &Path, rows: &str) -> Result<Vec<Watch>, String> {
    let build = main.join("build");
    fs::write(build.join("watches.toml"), rows).map_err(|e| e.to_string())?;
    Watch::all(&Build::at(build)).map_err(|e| e.to_string())
}

/// Where each of `sent` went.
fn addresses(sent: &[Sent]) -> Vec<&str> {
    sent.iter().map(|one| &*one.address).collect()
}

/// The one message among `tells`.
fn one(tells: &[Tell]) -> &Tell {
    match tells {
        [tell] => tell,
        others => panic!("one message, not {others:#?}"),
    }
}

/// Each reading is made by a daemon that just began. Breaks: tell it at each reading; forget it with the daemon; or leave
/// its end untold.
#[test]
fn an_alarm_is_told_once_and_its_end_once_across_restarts() {
    let mut bench = Bench::new(SITE);
    assert_eq!(bench.told_at(0, Some("")), []);
    let began = bench.told_at(1, Some("no answer"));
    let began = one(&began);
    assert_eq!((&*began.address, began.notice), (MANAGER, false));
    assert!(began.text.contains("`site`"), "{}", began.text);
    assert!(began.text.contains("\n> no answer"), "{}", began.text);
    assert_eq!(bench.told_at(2, Some("no answer")), []);

    let over = bench.told_at(3, Some(""));
    let over = one(&over);
    assert!(over.notice);
    assert!(over.text.contains("all is well again"), "{}", over.text);
    assert_eq!(bench.told_at(4, Some("")), []);
}

/// Break: take an alarm for told while any alarm stands, and the second one is lost.
#[test]
fn another_fault_during_an_alarm_is_told_with_the_one_before() {
    let mut bench = Bench::new(SITE);
    one(&bench.told_at(0, Some("no answer")));
    let other = bench.told_at(1, Some("no disk"));
    let text = &one(&other).text;
    assert!(
        text.contains("\n> no disk") && text.contains("\n> no answer"),
        "{text}"
    );
}

/// Break: count only the readings that say the same, and a fault whose words change each time is never told.
#[test]
fn a_fault_whose_words_change_is_told_at_its_count_of_readings() {
    let mut bench = Bench::new(&format!("{SITE}times = 3\n"));
    assert_eq!(bench.told_at(0, Some("502")), []);
    assert_eq!(bench.told_at(1, Some("503")), []);
    let told = bench.told_at(2, Some("504"));
    assert!(one(&told).text.contains("\n> 504"), "{told:#?}");
}

/// Break: keep the count across a reading that is well, and two faults an hour apart are an alarm.
#[test]
fn a_reading_as_told_begins_the_count_anew() {
    let mut bench = Bench::new(&format!("{SITE}times = 2\n"));
    assert_eq!(bench.told_at(0, Some("502")), []);
    assert_eq!(bench.told_at(1, Some("")), []);
    assert_eq!(bench.told_at(2, Some("502")), []);
    one(&bench.told_at(3, Some("502")));
}

/// Breaks: take a failed reading for one that found nothing, and the alarm ends though nobody looked; tell it by the hour
/// of the other tries; or tell it at each reading.
#[test]
fn a_watch_that_cannot_read_says_so_once_and_ends_no_alarm() {
    let mut bench = Bench::new(SITE);
    one(&bench.told_at(0, Some("no answer")));
    for minute in 1..4 {
        assert_eq!(bench.told_at(minute, None), [], "at {minute}");
    }
    let blind = bench.told_at(4, None);
    let text = &one(&blind).text;
    assert!(
        text.contains(
            "the reading of the watch `site`, without which it tells no alarm, since "
        ),
        "{text}"
    );
    assert_eq!(bench.told_at(5, None), []);

    let sees = bench.told_at(6, Some("no answer"));
    let text = &one(&sees).text;
    let works = "**Works again:**\n- the reading of the watch `site`, without which it tells no alarm, which failed from ";
    assert!(text.contains(works), "{text}");
}

/// Break: leave a watch that failed due, and one at an hour runs at each pass of one at a minute.
#[test]
fn a_watch_that_fails_keeps_its_pace() {
    let hourly = SITE
        .replace("\"site\"", "\"gone\"")
        .replace("\"1m\"", "\"1h\"");
    let bench = Bench::new(&format!("{SITE}{hourly}"));
    fs::write(bench.at("site"), "").expect("the site");
    let mut duty = bench.duty(System::default());
    let mut told = WatchesTold::default();
    let mut tried_at = |minute| {
        let now = noon() + SignedDuration::from_mins(minute);
        duty.pass(&mut told, now).expect("a pass");
        assert_eq!(duty.every(now), Duration::from_secs(60));
        duty.tried().len()
    };
    assert_eq!([0, 1, 59, 60].map(&mut tried_at), [2, 1, 1, 2]);
}

/// Break: log the error as the program wrote it, and the daemon's log keeps an address with its key.
#[test]
fn neither_the_log_nor_a_message_holds_an_address_that_a_program_names() {
    let row = SITE.replace("[\"site\"]", "[\"https://node.example/KEY\"]");
    let bench = Bench::new(&row.replace("\"3m\"", "\"0s\""));
    let mut duty = bench.duty(System::default());
    let pass = || duty.pass(&mut WatchesTold::default(), noon());
    let (passed, log) = Warnings::during(pass);
    assert_eq!(passed.expect("a pass"), []);
    assert!(log.contains("a watch did not read"), "{log}");
    let told = Failing::default().after(MANAGER, duty.tried(), noon());
    let text = told.expect("a message").text;
    for said in [log, text] {
        assert!(
            !said.contains("KEY") && said.contains("<removed>"),
            "{said}"
        );
    }
}

/// Break: leave what the threads used with them, and the turn's line in the log says that it started no program.
#[test]
fn a_pass_counts_the_programs_that_it_ran() {
    let other = SITE.replace("name = \"site\"", "name = \"other\"");
    let bench = Bench::new(&format!("{SITE}{other}"));
    fs::write(bench.at("site"), "").expect("the site");
    System::tell_ended(Used::ended);
    let before = Used::so_far();
    bench
        .duty(System::default())
        .pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    assert_eq!((Used::so_far() - before).programs, 2);
}

/// Break: end the program alone, and what it left holds its output open until the deadline: one more process a minute.
#[test]
fn what_a_program_started_ends_with_it() {
    let bench = Bench::new(&SITE.replace("\"show\"", "\"leaves\""));
    bench
        .at("build/checks/leaves")
        .script("#!/bin/sh\nsleep 300 &\necho no answer\n")
        .expect("a program");
    let mut duty = bench.duty(System::default());
    let tells = duty
        .pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    assert!(one(&tells).text.contains("no answer"), "{tells:#?}");
}

/// Break: cut what a program prints at the bound of a standing, and two that differ past it are one.
#[test]
fn a_standing_past_the_bound_is_no_reading() {
    let mut bench = Bench::new(&SITE.replace("\"3m\"", "\"0s\""));
    for length in [4_001, 100_000] {
        let told = bench.told_at(0, Some(&"x".repeat(length)));
        let text = &one(&told).text;
        assert!(text.contains("over 4000 characters"), "{text}");
        bench.failing = Failing::default();
        bench.told = WatchesTold::default();
    }
}

/// A runner under which no program goes on before as many have begun.
struct Together {
    all: usize,
    begun: Mutex<usize>,
    more: Condvar,
}

impl CommandRunner for Together {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut begun = self.begun.lock().expect("the count");
        *begun += 1;
        self.more.notify_all();
        let (begun, waited) = self
            .more
            .wait_timeout_while(begun, Duration::from_secs(10), |begun| *begun < self.all)
            .expect("the count");
        drop(begun);
        assert!(!waited.timed_out(), "the others wait for this one's end");
        System::default().run(command)
    }
}

/// Break: run them in turn, and one that hangs holds up each other one by its whole deadline.
#[test]
fn the_watches_of_a_pass_read_side_by_side() {
    let names = ["a", "b", "c", "d", "e"];
    let rows: String = names
        .map(|name| SITE.replace("name = \"site\"", &format!("name = \"{name}\"")))
        .concat();
    let bench = Bench::new(&rows);
    fs::write(bench.at("site"), "").expect("the site");
    let mut duty = bench.duty(Together {
        all: names.len(),
        begun: Mutex::default(),
        more: Condvar::new(),
    });
    duty.pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    assert_eq!(duty.tried().len(), names.len());
}

/// Breaks: let two rows share a name, and one's end is the other's; pass over a key that is misspelt.
#[test]
fn a_table_that_names_one_twice_or_an_unknown_key_is_refused() {
    let bench = Bench::new(SITE);
    let refused =
        |rows: &str| watches(bench.main.path(), rows).expect_err("it is refused");
    assert_eq!(
        refused(&format!("{SITE}{SITE}")),
        "watches.toml: two watches are named site"
    );
    assert!(refused(&format!("{SITE}time = 2\n")).contains("time"));
    assert!(refused(&SITE.replace("\"show\"", "\"../show\"")).contains("no name"));
}

/// Breaks: take an address that nobody reads, and the alarm is lost; or refuse a role, one of the company's
/// own among them, and no watch runs.
#[test]
fn a_table_whose_alarm_nobody_would_read_is_refused() {
    let bench = Bench::new(SITE);
    let roles = Build::compiled().path().join("roles.toml");
    fs::copy(roles, bench.at("build/roles.toml")).expect("the roles");
    let read = |to: &str| {
        let rows = SITE.replace("\"manager\"", &format!("{to:?}"));
        watches(bench.main.path(), &rows)
    };
    let own = "on-call/research/T-0001/Site";
    for to in ["manager", "release-operator", "on-call", RESEARCH, own] {
        assert_eq!(read(to).expect("it is read").len(), 1, "{to}");
    }
    for to in [
        "release-operatr",
        "developer/work/T-0001/Menu",
        "nobody/research/T-0001/Site",
        "developer/research/T-0001",
    ] {
        let refused = read(to).expect_err("it is refused");
        assert!(refused.contains("nobody reads"), "{refused}");
    }
}

/// Breaks: leave an alarm at a research as a word that calls nobody; or let it wait there once all is well.
#[test]
fn an_alarm_for_a_research_calls_a_free_member_until_it_is_over() {
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{RESEARCH:?}")));
    bench.desk.works(&[], &[]);
    assert_eq!(bench.sent_at(0, ""), []);
    let alarm = bench.sent_at(1, "no answer");
    assert_eq!(alarm.len(), 1, "{alarm:#?}");
    assert_eq!(alarm[0].address, RESEARCH);
    assert_eq!(bench.calls(), [RESEARCH]);

    let over = bench.sent_at(2, "");
    assert_eq!(over.len(), 1, "{over:#?}");
    assert!(over[0].text.contains("all is well again"), "{over:#?}");
    assert_eq!(bench.calls(), [""; 0]);
}

/// Breaks: leave a lead without an alarm that nobody read; tell it before the patience is over, twice, or though somebody
/// read it; or leave the lead without its end.
#[test]
fn a_lead_hears_an_alarm_that_nobody_read() {
    for is_read in [false, true] {
        let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{RESEARCH:?}")));
        bench.desk.works(&[], &[]);
        let alarm = bench.sent_at(0, "no answer");
        if is_read {
            bench.desk.works(&[], &[(RESEARCH, DEVELOPER)]);
            let (ids, at) = ([alarm[0].id], bench.desk.now.now().into());
            let room = &bench.desk.room;
            room.mark_read(DEVELOPER, &ids, at).expect("it is read");
        }
        assert_eq!(bench.sent_at(2, "no answer"), []);
        let late = bench.sent_at(3, "no answer");
        assert_eq!(late.len(), usize::from(!is_read), "{late:#?}");
        for word in &late {
            assert_eq!(word.address, TEAM_LEAD);
            assert!(word.text.contains("\n> no answer"), "{}", word.text);
        }
        assert_eq!(bench.sent_at(4, "no answer"), []);
        let over = bench.sent_at(5, "");
        assert_eq!(over.len(), 1 + late.len(), "{over:#?}");
    }
}

/// Break: forget with an alarm that a lead heard it, and the lead goes on with a fault that is another one or over.
#[test]
fn a_lead_who_heard_an_alarm_hears_its_change_and_its_end() {
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{RESEARCH:?}")));
    bench.desk.works(&[], &[]);
    bench.sent_at(0, "no answer");
    assert_eq!(addresses(&bench.sent_at(3, "no answer")), [TEAM_LEAD]);
    let both = [RESEARCH, LEAD];
    assert_eq!(addresses(&bench.sent_at(4, "no disk")), both);
    assert_eq!(bench.calls(), [RESEARCH]);
    assert_eq!(addresses(&bench.sent_at(5, "")), both);
    assert_eq!(addresses(&bench.sent_at(6, "no answer")), [RESEARCH]);
}

/// Break: send the end to the research alone, where an alarm went to a lead since it was not known who works on what.
#[test]
fn an_alarm_before_it_is_known_who_works_goes_to_a_lead_with_its_end() {
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{RESEARCH:?}")));
    assert_eq!(addresses(&bench.sent_at(0, "no answer")), [TEAM_LEAD]);
    bench.desk.works(&[], &[]);
    assert_eq!(addresses(&bench.sent_at(1, "")), [LEAD]);
}

/// Break: tell a research that its watch can't read, by a notice, which calls nobody there.
#[test]
fn a_lead_hears_of_a_watch_for_a_research_that_cannot_read() {
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{RESEARCH:?}")));
    let mut duty = bench.duty(System::default());
    duty.pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    let to: Vec<&str> = duty.tried().iter().map(|one| &*one.to).collect();
    assert_eq!(to, [TEAM_LEAD]);
}

/// Break: look at an alarm again at the pace of its watch alone, and a lead of a slow one hears late that nobody read it.
#[test]
fn an_alarm_of_a_slow_watch_is_looked_at_again_after_its_patience() {
    let rows = SITE.replace("\"manager\"", &format!("{RESEARCH:?}"));
    let bench = Bench::new(&rows.replace("\"1m\"", "\"1h\""));
    bench.desk.works(&[], &[]);
    fs::write(bench.at("site"), "no answer").expect("the site");
    let mut duty = bench.duty(System::default());
    let told = duty.pass(&mut WatchesTold::default(), noon());
    one(&told.expect("a pass"));
    assert_eq!(duty.every(noon()), Duration::from_secs(180));
}

/// Breaks: leave an alarm at a research of no open task, where nobody comes and it ends unread; or its end.
#[test]
fn a_lead_hears_an_alarm_for_a_research_of_no_open_task() {
    let gone = "developer/research/T-9999/Site";
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{gone:?}")));
    bench.desk.works(&[], &[]);
    let alarm = bench.sent_at(0, "no answer");
    assert_eq!(addresses(&alarm), [TEAM_LEAD]);
    assert_eq!(bench.calls(), [""; 0]);
    let over = bench.sent_at(1, "");
    assert_eq!(addresses(&over), [LEAD]);
    assert!(over[0].text.contains("all is well again"), "{over:#?}");
}

/// Break: tell the change or the end of an alarm to the role again, and the other lead gets it, who is the freer one, while
/// the first goes on with a fault that is another one or over.
#[test]
fn the_lead_that_an_alarm_reached_hears_what_follows_and_no_other_does() {
    let leads = ["local_first", "local_second"];
    for to in [TEAM_LEAD, RESEARCH] {
        let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{to:?}")));
        bench.desk.works(&[], &[]);
        for (lead, name) in leads.iter().zip(["ann", "ben"]) {
            bench.desk.hire(lead, name, TEAM_LEAD);
        }
        let hears = |minute, text| -> Vec<String> {
            let sent = bench.sent_at(minute, text).into_iter();
            let reached = sent.flat_map(|one| one.to);
            reached.filter(|to| leads.contains(&&**to)).collect()
        };
        let mut first = hears(0, "no answer");
        first.extend(hears(3, "no answer"));
        assert_eq!(first.len(), 1, "{to}: {first:?}");
        assert_eq!(hears(4, "no disk"), first, "{to}");
        assert_eq!(hears(5, "no network"), first, "{to}");
        assert_eq!(hears(6, ""), first, "{to}");
    }
}

/// Break: leave a new alarm to the lead who heard the last one though they are at rest, and nobody reads it.
#[test]
fn a_lead_at_work_hears_the_alarm_that_follows_one_of_a_lead_at_rest() {
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{TEAM_LEAD:?}")));
    for name in ["local_ann", "local_ben"] {
        bench.desk.hire(name, name, TEAM_LEAD);
    }
    let first = bench.sent_at(0, "no answer").remove(0).to;
    bench.desk.roster(
        Change::Rest(staff::rest(&first[0], "2026-12-08T12:00:00+00:00")),
        "staff rest",
    );
    let next = bench.sent_at(1, "no disk");
    let [alarm, word] = &next[..] else {
        panic!("one for each lead, not {next:#?}")
    };
    assert!(!alarm.notice && alarm.to != first, "{alarm:#?}");
    assert!(word.notice && word.to == first, "{word:#?}");
}

/// Break: go on by the lead who heard the alarm and left the staff since, and each word that follows goes to whichever lead is free.
#[test]
fn another_lead_goes_on_with_the_alarm_of_one_who_left() {
    let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{TEAM_LEAD:?}")));
    for name in ["local_ann", "local_ben", "local_cat"] {
        bench.desk.hire(name, name, TEAM_LEAD);
    }
    let first = bench.sent_at(0, "no answer").remove(0).to;
    let left = Change::Fired {
        at: "2026-12-08T12:00:00+00:00".parse().expect("a moment"),
        name: first[0].clone(),
    };
    bench.desk.roster(left, "staff fire");
    let next = bench.sent_at(1, "no disk");
    let [alarm] = &next[..] else {
        panic!("one for the lead who goes on, not {next:#?}")
    };
    assert!(!alarm.notice && alarm.to != first, "{alarm:#?}");
    assert!(!alarm.text.contains("can't be reached"), "{alarm:#?}");
    for (minute, text) in [(2, "no network"), (3, "")] {
        let sent = bench.sent_at(minute, text);
        let to: Vec<_> = sent.iter().map(|one| &one.to).collect();
        assert_eq!(to, [&alarm.to], "{text}");
    }
}

/// Break: send the next alarm to who heard the last one alone, though the watch tells somebody else by now.
#[test]
fn an_alarm_goes_to_the_new_address_of_its_watch() {
    let mut bench = Bench::new(&SITE.replace("\"manager\"", &format!("{TEAM_LEAD:?}")));
    assert_eq!(addresses(&bench.sent_at(0, "no answer")), [TEAM_LEAD]);
    SITE.clone_into(&mut bench.rows);
    let next = bench.sent_at(1, "no disk");
    assert_eq!(addresses(&next), [MANAGER, LEAD]);
    assert!(!next[0].notice && next[1].notice, "{next:#?}");
    let over = bench.sent_at(2, "");
    let mut over = addresses(&over);
    over.sort_unstable();
    assert_eq!(over, [LEAD, MANAGER]);
}

/// An alarm for a role that nobody has, or whose members all rest, reaches the managers. Break: take who heard it for no
/// member of the role, and each change after it reaches a manager twice, as an alarm and as a word to who heard the last one.
#[test]
fn the_managers_hear_each_change_of_an_alarm_once_while_nobody_else_can() {
    for to in [TEAM_LEAD, "release-operator"] {
        let bench = Bench::new(&SITE.replace("\"manager\"", &format!("{to:?}")));
        if to == TEAM_LEAD {
            bench.desk.hire(LEAD, LEAD, TEAM_LEAD);
            let rest = staff::rest(LEAD, "2026-12-08T12:00:00+00:00");
            bench.desk.roster(Change::Rest(rest), "staff rest");
        }
        let texts = ["no answer", "no disk", "no network", ""];
        for (minute, text) in (0..).zip(texts) {
            let sent = bench.sent_at(minute, text);
            assert_eq!(addresses(&sent), [MANAGER], "{to}, {text:?}: {sent:#?}");
        }
    }
}

/// Break: go on by a lead who heard the alarm and is off since then. The managers hear each change twice where nobody else is
/// there, and in the place of another lead who is.
#[test]
fn nobody_hears_an_alarm_in_place_of_a_lead_who_is_off_since() {
    let leads = [(LEAD, "ann"), ("local_ben", "ben")];
    for hired in [&leads[..1], &leads] {
        let mut bench =
            Bench::new(&SITE.replace("\"manager\"", &format!("{TEAM_LEAD:?}")));
        for (lead, name) in hired {
            bench.desk.hire(lead, name, TEAM_LEAD);
        }
        let first = bench.sent_at(0, "no answer").remove(0).to;
        let heard = hired.iter().find(|(lead, _)| first == [*lead]);
        let (_, name) = heard.expect("a lead heard it");
        let duties = Arc::get_mut(&mut bench.desk.duties).expect("the duties");
        duties.sends.settings = settings(off(name));
        for (minute, text) in (1..).zip(["no disk", "no network", ""]) {
            let sent = bench.sent_at(minute, text);
            let to: Vec<_> = sent.iter().flat_map(|one| &one.to).collect();
            let other = hired.iter().find(|(lead, _)| first != [*lead]);
            let reader = other.map_or("local_manager", |(lead, _)| lead);
            assert_eq!(to, [reader], "{hired:?}, {text:?}: {sent:#?}");
        }
    }
}

/// Break: tell an alarm that nobody read to the lead who heard the one before and is off since, and the managers get it
/// though another lead is at work.
#[test]
fn another_lead_hears_an_unread_alarm_in_place_of_one_who_is_off_since() {
    let mut bench = Bench::new(&SITE.replace("\"manager\"", &format!("{RESEARCH:?}")));
    bench.desk.works(&[], &[]);
    let leads = [(LEAD, "ann"), ("local_ben", "ben")];
    for (lead, name) in leads {
        bench.desk.hire(lead, name, TEAM_LEAD);
    }
    bench.sent_at(0, "no answer");
    let first = bench.sent_at(3, "no answer").remove(0).to;
    let [(_, off_since), (other, _)] = match first == [LEAD] {
        true => leads,
        false => [leads[1], leads[0]],
    };
    assert_eq!(
        addresses(&bench.sent_at(4, "no disk")),
        [RESEARCH, &first[0]]
    );
    let duties = Arc::get_mut(&mut bench.desk.duties).expect("the duties");
    duties.sends.settings = settings(off(off_since));
    let unread = bench.sent_at(7, "no disk");
    let to: Vec<_> = unread.iter().flat_map(|one| &one.to).collect();
    assert_eq!(to, [other], "{unread:#?}");
    assert_eq!(addresses(&bench.sent_at(8, "")), [RESEARCH, other]);
}

/// Break: end the pass at a role that nobody has and co does not know, and no watch tells anything.
#[test]
fn a_lead_hears_each_change_of_an_alarm_for_a_role_that_nobody_has() {
    let mut bench = Bench::new(SITE);
    let roles = Build::compiled().path().join("roles.toml");
    fs::copy(roles, bench.at("build/roles.toml")).expect("the roles");
    bench.rows = SITE.replace("\"manager\"", "\"on-call\"");
    for (minute, text) in (0..).zip(["no answer", "no disk", ""]) {
        let sent = bench.sent_at(minute, text);
        assert_eq!(addresses(&sent), [TEAM_LEAD], "{text:?}: {sent:#?}");
    }
}

/// Break: quote the beginning of what a program that failed wrote, and its reader does not learn why.
#[test]
fn a_watch_that_cannot_read_is_told_with_the_last_line_of_its_error() {
    let bench = Bench::new(
        &SITE
            .replace("\"show\"", "\"fails\"")
            .replace("\"3m\"", "\"0s\""),
    );
    let lines = "for step in one two three four; do echo \"step $step\" >&2; done";
    bench
        .at("build/checks/fails")
        .script(&format!(
            "#!/bin/sh\n{lines}\necho 'no route' >&2\nexit 1\n"
        ))
        .expect("a program");
    let mut duty = bench.duty(System::default());
    duty.pass(&mut WatchesTold::default(), noon())
        .expect("a pass");
    let told = Failing::default().after(MANAGER, duty.tried(), noon());
    let text = told.expect("a message").text;
    assert!(text.ends_with("\n> no route"), "{text}");
}
