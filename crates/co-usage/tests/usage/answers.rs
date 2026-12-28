//! An answer reads only the logs that grew since the last, and a restarted tally goes on from the reads it kept.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

use co_usage::{
    Ask,
    Document,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use co_core::Presence;

use crate::fixture::{
    Company,
    Counts,
    Line,
    MODEL,
    Tool,
    co,
    job,
    opened,
};

/// A developer's transcript with turns on two tasks and a subagent, and the manager's.
fn company() -> Company {
    let company = Company::new();
    company.running("cd", "local_d", Some("idle"));
    company.transcript("cd").write(&[
        Line::user("Work on T-0001", "12:00"),
        Line::assistant("d1", 1, vec![Tool::agent("tu1", "follow-up")], ""),
        Line::user("Work on T-0002", "12:01"),
        Line::assistant("d2", 2, vec![], ""),
    ]);
    company.transcript("m").write(&[
        Line::user("How is T-0002?", "12:00"),
        Line::assistant("m1", 5000, vec![], ""),
    ]);
    company
}

#[test]
fn a_second_answer_with_no_new_line_reads_no_log() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let read = tally.opened();
    let answer = tally.answer(&co(), Timestamp::UNIX_EPOCH);

    assert_eq!(tally.answer(&co(), Timestamp::UNIX_EPOCH), answer);
    assert_eq!(tally.opened(), read);
}

/// The answers come long after the folders were written, so what a listing read of them is kept. Breaks: read each folder
/// at each answer; keep one that changed since; or keep one written in the moment of its listing.
#[test]
fn an_answer_reads_only_the_folders_that_changed() {
    let company = company();
    let later = "2200-01-01T00:00:00Z".parse().expect("a moment");
    let at_once = company.tally();
    at_once.first_pass();
    let read = at_once.folders_read();
    at_once.answer(&co(), Timestamp::UNIX_EPOCH);
    assert_eq!(
        at_once.folders_read(),
        2 * read,
        "each as new as its listing"
    );

    let tally = company.tally();
    tally.first_pass();
    let before = tally.answer(&co(), later);
    let read = tally.folders_read();
    assert_eq!(tally.answer(&co(), later), before);
    assert_eq!(tally.folders_read(), read);

    company.transcript("cd2").write(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("n1", 77, vec![], ""),
    ]);
    company.running("cd2", "local_d", Some("idle"));
    let after = tally.answer(&co(), later);
    assert_eq!(
        tally.folders_read(),
        read + 1,
        "the folder of the new transcript"
    );
    assert_eq!(after.input("T-0001") - before.input("T-0001"), 77);
}

#[test]
fn an_answer_reads_on_only_the_log_that_grew() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    let read = tally.opened();

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
    ]);
    let after = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    assert_eq!(tally.opened(), read + 1);
    assert_eq!(after.input("T-0001") - before.input("T-0001"), 99);
}

/// Break: compare the ask's time alone, or keep the answer past its minute.
#[test]
fn an_equal_ask_within_a_minute_takes_the_last_answer_and_reads_no_log() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.served(&co(), Timestamp::UNIX_EPOCH);
    let read = tally.opened();

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
    ]);
    let within = Timestamp::UNIX_EPOCH + SignedDuration::from_secs(59);
    assert_eq!(tally.served(&co(), within), before);
    assert_eq!(tally.opened(), read);

    let after =
        tally.served(&co(), Timestamp::UNIX_EPOCH + SignedDuration::from_secs(60));
    assert_eq!(after.input("T-0001") - before.input("T-0001"), 99);
}

/// Break: keep an answer whatever it left unread.
#[test]
fn an_answer_that_left_a_place_unread_serves_no_second_ask() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let project = company.project();
    let set = |mode: u32| {
        fs::set_permissions(&project, Permissions::from_mode(mode))
            .unwrap_or_else(|e| panic!("{e}"))
    };

    set(0o000);
    let half = tally.served(&co(), Timestamp::UNIX_EPOCH);
    set(0o755);
    assert_eq!(half.unlisted, 1);
    assert_eq!(tally.served(&co(), Timestamp::UNIX_EPOCH).unlisted, 0);
}

/// Break: compare the whole staff list, whose counts change with every message.
#[test]
fn a_staff_row_whose_state_or_counts_changed_takes_the_last_answer() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.served(&co(), Timestamp::UNIX_EPOCH);
    let read = tally.opened();
    let mut busier = co();
    for row in busier.staff.iter_mut().flatten() {
        row.state = Presence::Working;
        row.unread += 3;
        row.since = Some(opened());
    }

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
    ]);
    assert_eq!(tally.served(&busier, Timestamp::UNIX_EPOCH), before);
    assert_eq!(tally.opened(), read);
}

/// Break: compare the whole task list, whose titles, blockers, verdicts and counts of decisions change all day.
#[test]
fn a_task_whose_title_or_decisions_changed_takes_the_last_answer() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.served(&co(), Timestamp::UNIX_EPOCH);
    let read = tally.opened();
    let mut later = co();
    for task in &mut later.tasks {
        task.title.push_str(", renamed");
        task.decisions += 2;
    }

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
    ]);
    assert_eq!(tally.served(&later, Timestamp::UNIX_EPOCH), before);
    assert_eq!(tally.opened(), read);
}

/// Break: leave the members' roles out of the comparison.
#[test]
fn a_member_in_another_role_is_answered_anew() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    tally.served(&co(), Timestamp::UNIX_EPOCH);
    let mut moved = co();
    for row in moved.staff.iter_mut().flatten() {
        row.role = "developer".to_owned();
    }

    assert_eq!(
        tally.served(&moved, Timestamp::UNIX_EPOCH),
        tally.answer(&moved, Timestamp::UNIX_EPOCH)
    );
}

/// Break: serve the last answer to any ask.
#[test]
fn another_ask_within_the_minute_is_answered_anew() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let all = tally.served(&co(), Timestamp::UNIX_EPOCH);
    let none = Ask {
        tasks: Vec::new(),
        ..co()
    };

    assert_ne!(tally.served(&none, Timestamp::UNIX_EPOCH), all);
    assert_eq!(
        tally.served(&none, Timestamp::UNIX_EPOCH),
        tally.answer(&none, Timestamp::UNIX_EPOCH)
    );
}

/// Break: take the clock's going back for a young answer.
#[test]
fn an_answer_from_a_later_clock_serves_no_earlier_ask() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let later = Timestamp::UNIX_EPOCH + SignedDuration::from_secs(3600);
    let before = tally.served(&co(), later);

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
    ]);
    let earlier = tally.served(&co(), Timestamp::UNIX_EPOCH);
    assert_eq!(earlier.input("T-0001") - before.input("T-0001"), 99);
}

/// Break: count each turn whatever its day, and an old task leads the week; or keep a week's answer, and the next whole
/// one that has to wait shows the week.
#[test]
fn a_count_since_a_day_leaves_the_earlier_turns_out_and_stands_in_for_no_whole_one() {
    let company = company();
    let transcript = company.transcript("cd");
    transcript.append(&[
        Line::user("Work on T-0002", "13:00").stamped("2026-11-05T00:00:00Z"),
        Line::assistant("d99", 99, vec![], "").stamped("2026-11-05T00:00:01Z"),
    ]);
    let tally = company.tally();
    let since = |day: &str| {
        let ask = Ask {
            since: Some(day.parse().unwrap()),
            ..co()
        };
        tally.answer(&ask, Timestamp::UNIX_EPOCH)
    };
    assert!(since("2026-11-05").pending > 0, "the logs are not read yet");
    tally.first_pass();
    let whole = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    let week = since("2026-11-05");
    assert_eq!((week.pending, week.input("T-0002")), (0, 99));
    assert_eq!(week.input("T-0001"), 0);
    assert_eq!(since("2026-11-06").input("T-0002"), 0);
    assert_eq!(
        since("2026-11-01").inputs(),
        whole.inputs(),
        "from its first day on, it is the whole"
    );
    assert_eq!(
        tally.answer(&co(), Timestamp::UNIX_EPOCH).inputs(),
        whole.inputs()
    );
}

#[test]
fn a_restart_resumes_each_log_from_its_kept_position() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.answer(&co(), Timestamp::UNIX_EPOCH);

    let restarted = company.tally();
    restarted.first_pass();
    assert_eq!(restarted.opened(), 0);
    assert_eq!(restarted.answer(&co(), Timestamp::UNIX_EPOCH), before);

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
    ]);
    let grown = company.tally();
    grown.first_pass();
    assert_eq!(grown.opened(), 1);
    assert_eq!(
        grown.answer(&co(), Timestamp::UNIX_EPOCH).input("T-0001")
            - before.input("T-0001"),
        99
    );
}

/// What a log adds while its reads can't be kept is kept with what it adds next.
#[test]
fn a_read_that_could_not_be_kept_is_kept_with_the_next() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let transcript = company.transcript("cd");
    let kept = company.places().kept.join("logs");
    let mode = |mode: u32| {
        fs::set_permissions(&kept, Permissions::from_mode(mode))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    mode(0o500);
    transcript.append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d99", 99, vec![], ""),
        Line::user("Work on T-0002", "14:00"),
    ]);
    tally.answer(&co(), Timestamp::UNIX_EPOCH);
    mode(0o700);
    assert!(!company.kept_whole(), "the read was kept");
    transcript.append(&[
        Line::assistant("d98", 98, vec![], ""),
        Line::user("Work on T-0001", "15:00"),
    ]);
    let after = tally.answer(&co(), Timestamp::UNIX_EPOCH);

    let restarted = company.tally();
    restarted.first_pass();
    assert_eq!(restarted.opened(), 0);
    assert_eq!(
        restarted.answer(&co(), Timestamp::UNIX_EPOCH).inputs(),
        after.inputs()
    );
}

#[test]
fn reads_another_build_kept_are_read_again() {
    // A turn kept before a model's price was listed stayed at $0.
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    company.rebuilt();

    let restarted = company.tally();
    restarted.first_pass();
    assert_eq!(restarted.opened(), tally.opened());
    assert_eq!(restarted.answer(&co(), Timestamp::UNIX_EPOCH), before);
}

/// Breaks: go on at the prices of the start; read every log again at the same prices; answer a new table from the reads or
/// the answer of the one before.
#[test]
fn another_price_has_every_log_counted_again_while_the_tally_runs() {
    let company = company();
    let tally = company.tally();
    tally.first_pass();
    let before = tally.served(&co(), Timestamp::UNIX_EPOCH);
    let read = tally.opened();
    tally.first_pass();
    assert_eq!(tally.opened(), read, "the same prices");

    // Four times the list price of each kind of token.
    company.reprice(&format!(
        "[page.own]\nurl = \"https://example.com\"\nread = \"2026-01-31\"\n[model.\"{MODEL}\"]\npage = \"own\"\n\
         card = {{ input = 16.0, write_5m = 20.0, write_1h = 32.0, read = 0.8, output = 80.0 }}\n"
    ));
    tally.first_pass();
    let after = tally.served(&co(), Timestamp::UNIX_EPOCH);
    let spent = |document: &Document| document.days.values().sum::<f64>();
    assert!(spent(&before) > 0.0);
    assert!(
        (spent(&after) - 4.0 * spent(&before)).abs() < 1e-3,
        "{} after {}",
        spent(&after),
        spent(&before)
    );
    assert_eq!(after.inputs(), before.inputs());

    let restarted = company.tally();
    restarted.first_pass();
    assert_eq!(restarted.opened(), 0, "kept at the new prices");
}

#[test]
fn a_new_build_answers_the_last_full_totals_until_it_has_read_every_log_again() {
    // After a co-usage change the daemon reads every log again, and what it has read at its start is not all the
    // company has spent.
    let company = company();
    company.ran("local_d", &job("2026-11-01T12:00:00Z", 700, 0.02));
    let first = company.tally();
    first.first_pass();
    let full = first.answer(&co(), Timestamp::UNIX_EPOCH);
    company.rebuilt();
    let tally = company.tally();

    let during = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    assert!(during.pending > 0);
    assert_eq!(during.kept, Some(Timestamp::UNIX_EPOCH));
    assert_eq!(
        (&during.tasks, &during.untied, &during.jobs, &during.days),
        (&full.tasks, &full.untied, &full.jobs, &full.days)
    );

    tally.first_pass();
    let after = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    assert_eq!((after.pending, after.kept), (0, None));
    assert_eq!(after.tasks, full.tasks);
}

#[test]
fn an_answer_whose_listing_failed_is_not_kept() {
    // The project folder fails to list from the start: the answer holds no transcript's spend.
    let company = company();
    let project = company.project();
    fs::set_permissions(&project, Permissions::from_mode(0o000))
        .unwrap_or_else(|e| panic!("{e}"));
    let partial = company.answer(&co());
    fs::set_permissions(&project, Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(partial.unlisted, 1);
    company.rebuilt();

    assert_eq!(company.tally().answer(&co(), Timestamp::now()).kept, None);
}

impl Company {
    /// Marks the reads it kept as another build's.
    fn rebuilt(&self) {
        fs::write(self.places().kept.join("code"), "another build")
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// A tally's answer after one good pass and its answer again with the project folder's mode set to `mode`, the
    /// mode put back after.
    fn answered_under(&self, mode: u32) -> (Document, Document) {
        let tally = self.tally();
        tally.first_pass();
        let before = tally.answer(&co(), Timestamp::UNIX_EPOCH);
        let project = self.project();
        let set = |mode: u32| {
            fs::set_permissions(&project, Permissions::from_mode(mode))
                .unwrap_or_else(|e| panic!("{e}"));
        };
        set(mode);
        let during = tally.answer(&co(), Timestamp::UNIX_EPOCH);
        set(0o755);
        (before, during)
    }

    /// A tally's answer after one good pass and its answer again once `gone` is removed.
    fn answered_without(&self, gone: &Path) -> (Document, Document) {
        let tally = self.tally();
        tally.first_pass();
        let before = tally.answer(&co(), Timestamp::UNIX_EPOCH);
        if gone.is_dir() {
            fs::remove_dir_all(gone).unwrap_or_else(|e| panic!("{e}"));
        } else {
            fs::remove_file(gone).unwrap_or_else(|e| panic!("{e}"));
        }
        (before, tally.answer(&co(), Timestamp::UNIX_EPOCH))
    }

    /// Whether a tally started now reads no log: every log's read is kept.
    fn kept_whole(&self) -> bool {
        let restarted = self.tally();
        restarted.first_pass();
        restarted.opened() == 0
    }
}

#[test]
fn a_folder_that_fails_to_list_keeps_its_logs_as_last_read() {
    // Read as every transcript in it deleted, a project folder that fails to list would drop their spend from the
    // answer, and the tally would remove what it kept of them.
    let company = company();
    let (before, during) = company.answered_under(0o000);
    assert_eq!(
        Document {
            unlisted: 0,
            ..during.clone()
        },
        before
    );
    assert_eq!(during.unlisted, 1);
    assert!(company.kept_whole());
}

#[test]
fn logs_whose_stat_fails_stand_as_last_read() {
    // A folder that lists but whose entries cannot be read: each transcript's stat fails.
    let company = company();
    let (before, during) = company.answered_under(0o444);
    assert_eq!(
        Document {
            unlisted: 0,
            ..during.clone()
        },
        before
    );
    assert_eq!(during.unlisted, 2);
    assert!(company.kept_whole());
}

#[test]
fn a_deleted_transcript_drops_its_spend() {
    let company = company();
    let (before, after) = company.answered_without(&company.transcript("m").0);
    assert_eq!(before.input("T-0002") - after.input("T-0002"), 5000);
    assert_eq!(after.unlisted, 0);
}

#[test]
fn a_projects_folder_gone_drops_every_transcripts_spend() {
    let company = company();
    let (before, after) = company.answered_without(&company.places().projects);
    assert!(!before.tasks.is_empty());
    assert!(after.tasks.is_empty());
    assert_eq!(after.unlisted, 0);
}

/// Breaks: take a message log or session records that do not list for none; or let the listing of the logs set the count
/// anew after the message log was read, and an answer before the first pass ends counts as whole.
#[test]
fn a_message_log_or_session_records_that_do_not_list_count_as_not_read() {
    let places =
        |company: &Company| [company.places().messages, company.places().sessions.0];
    for place in 0..2 {
        let company = company();
        let folder = &places(&company)[place];
        if folder.is_dir() {
            fs::remove_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
        }
        fs::write(folder, "").unwrap_or_else(|e| panic!("{e}"));
        let first = company
            .tally()
            .answer(&co(), Timestamp::UNIX_EPOCH)
            .unlisted;
        assert_eq!(
            (first, company.answer(&co()).unlisted),
            (1, 1),
            "{}",
            folder.display()
        );
    }
}
