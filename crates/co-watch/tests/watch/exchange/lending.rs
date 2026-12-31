//! A stored conversation is summed up in a chat with nothing to do before its cache ends, and that chat gets its own one back.

use std::{
    fs::OpenOptions,
    io::Write as _,
};

use co_core::{
    ActionSummed,
    PrLinked,
    PrSettled,
    PrState,
    Summed,
};
use co_fixtures::{
    tasks::pull,
    two_chats::REQUEST,
};
use co_store::{
    action::Endings,
    roster::{
        Rest,
        TellsConversation,
    },
};

use super::*;

/// The cache of the worker's conversation ends an hour after its last call, at 13:00.
const RULE: &str = "[rest]\nover = 1000\ncached = \"1h\"\nsummed_before = \"10m\"\n";
/// Within the last ten minutes of it.
const LATE: &str = "2026-12-17T12:51:00Z";

impl Case {
    /// The worker went from its row to the next one, so that the first one's conversation lies in the store with no summary; the
    /// reader has nothing to do.
    fn left() -> Outcome<Case> {
        Case::left_with(&[WORKER.action])
    }

    /// The same, where that conversation knows `known`, the first row among them.
    fn left_with(known: &[&str]) -> Outcome<Case> {
        let mut case = Case::open()?;
        fs::write(case.build.path().join("fresh.toml"), RULE)?;
        case.folder.create("Shop", &session("local_manager"));
        let plan = "| task | owner | state |\n|---|---|---|\n| Menu: the soup | dev-1 | open |\n| Bell: the ring | dev-1 | open |\n| Lamp: the oil | dev-1 | open |\n";
        fs::write(case.folder.root().join("T-0001/plan.md"), plan)?;
        for row in ["Menu", "Lamp", "Bell"] {
            case.takes(&WORKER, row)?;
        }
        let actions: Result<Vec<Action>, _> =
            known.iter().map(|one| one.parse()).collect();
        let holds = Change::Holds(Holds {
            at: "2026-12-17T09:31:00+00:00".parse()?,
            session: WORKER.session.to_owned(),
            conversation: WORKER.conversation.to_owned(),
            actions: actions?,
            begun: false,
            given: Vec::new(),
        });
        let lines = [holds.line()?];
        case.folder
            .store()
            .write(|write| write.add_lines("staff", &lines, "staff"))?;
        case.next(BELL)?;
        assert_eq!(case.pass(NOW)?.len(), 1);
        assert_eq!(case.pass("2026-12-17T12:11:00Z")?, []);
        case.set(|state| (state.up, state.free) = (true, vec![READER.session]));
        Ok(case)
    }

    /// Where the reader's chat reads its conversation.
    fn reads(&self) -> PathBuf {
        READER.transcript(&Home::at(self.home.path()))
    }

    /// The chat of the reader starts, and a turn with a prompt at `time` runs there and ends.
    fn turn(&self, time: &str) -> Outcome {
        self.turn_of(time, r#""origin":{"kind":"plugin"}"#)
    }

    /// The same, where the prompt's entry says of its sender what `from` holds.
    fn turn_of(&self, time: &str, from: &str) -> Outcome {
        let mut file = OpenOptions::new().append(true).open(self.reads())?;
        writeln!(
            file,
            r#"{{"type":"user","uuid":"p-{time}","timestamp":"2026-12-17T{time}Z",{from},"message":{{"content":"Go on."}}}}"#
        )?;
        writeln!(
            file,
            r#"{{"type":"assistant","uuid":"a-{time}","timestamp":"2026-12-17T{time}Z","message":{{"content":[{{"type":"text","text":"Done."}}],"usage":{{"input_tokens":70000}}}}}}"#
        )?;
        self.set(|state| state.up = true);
        Ok(())
    }

    /// Whether the reader may write how far the worker's first row is.
    fn lets(&self) -> Outcome<bool> {
        let store = self.folder.store().reading();
        let roster = store.roster()?;
        let action = WORKER.action();
        let task = action.task(store)?.ok_or("its task")?;
        let runs = READER.conversation.to_owned();
        let by = (&*roster, (READER.session, &runs as &dyn TellsConversation));
        Ok(Endings::of(store).lets_sum_up(by, &task, &action)?)
    }

    fn ended(&self) -> usize {
        self.chats.0.lock().expect("no panic").ended
    }
}

/// Break: have the ask for a summary, whose time runs out, wait for what is read for another chat's review.
#[test]
fn a_chat_that_sums_up_waits_for_no_review() -> Outcome {
    let mut case = Case::left()?;
    case.next("developer/review/acme/shop#8")?;
    let late = LATE.parse()?;
    for session in [READER.session, WORKER.session] {
        let tells = case.duty.pass(&mut case.told, late)?;
        let told: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
        assert_eq!(told, [session]);
        let at_once = case.duty.next(late) == Some(late);
        assert_eq!(at_once, session == READER.session);
        // The process of the other chat runs still.
        case.set(|state| state.up = true);
    }
    Ok(())
}

/// Breaks: leave the stored conversation unasked; ask long before its cache ends; copy it; let the reader say how far the row is
/// before it has the conversation, or once that went back; take the start of its chat for the end of the turn; keep the lent
/// one there; lose what the turn added, or the reader's own; let the messages that came meanwhile go with it, also where the
/// word of them did not go out; or ask again where there was no work since.
#[test]
fn a_free_chat_sums_up_a_stored_conversation_and_gets_its_own_back() -> Outcome {
    let mut case = Case::left()?;
    let stored = case.stored(WORKER.action)?;
    let (talk, review) = (found(&stored)?, found(&case.reads())?);
    let seen = case.duty.home.cache("co/seen").join(READER.conversation);
    let read = fs::read_to_string(&seen)?;
    assert_eq!(case.pass("2026-12-17T12:49:00Z")?, []);
    assert_eq!(
        case.duty.next("2026-12-17T12:49:00Z".parse()?),
        Some("2026-12-17T12:50:00Z".parse()?)
    );
    assert!(!case.lets()?);

    let tells = case.pass(LATE)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, READER.session);
    let command = format!("\n- `co summary {} --body-file -`", WORKER.action);
    assert!(
        tell.text.contains(&command) && tell.text.contains("2026-12-17T13:00:00"),
        "{}",
        tell.text
    );
    assert_eq!(found(&case.reads())?, talk);
    assert!(!stored.exists() && !seen.exists());
    assert!(case.lets()?);

    assert_eq!(
        case.pass("2026-12-17T12:52:00Z")?,
        [],
        "its turn is to come"
    );
    assert_eq!(found(&case.reads())?, talk);
    case.turn("12:52:10")?;
    case.set(|state| {
        state.keeps = Some("a turn runs in it".to_owned());
        state.read = MESSAGE.parse().into_iter().collect();
    });
    assert_eq!(case.pass("2026-12-17T12:52:30Z")?, []);
    assert!(case.duty.waits && !stored.exists());

    case.set(|state| state.keeps = None);
    let told = case.told.clone();
    let tells = case.pass("2026-12-17T12:53:00Z")?;
    assert_eq!(tells.len(), 1, "{tells:?}");
    // The message is not known to be out.
    case.told = told;
    assert_eq!(case.pass("2026-12-17T12:54:00Z")?, tells);
    let staff = case.folder.store().read_log("staff")?;
    let lines = staff.lines().filter(|line| line.contains(r#""lent""#));
    assert_eq!(lines.count(), 2, "a stop given since the first one holds");
    assert_eq!(case.pass("2026-12-17T12:55:00Z")?, []);
    assert!(tells[0].address == READER.session && tells[0].text.contains(MESSAGE));
    let (text, inode) = found(&stored)?;
    assert!(text.starts_with(&talk.0) && text.contains("12:52:10") && inode == talk.1);
    assert_eq!(found(&case.reads())?, review);
    assert_eq!(fs::read_to_string(&seen)?, read);
    assert!(!case.lets()?);
    assert_eq!(case.pass("2026-12-17T13:45:00Z")?, [], "it was asked");
    assert_eq!(found(&stored)?, (text, inode));
    Ok(())
}

/// Another chat started the one that has the lent conversation, whose process had ended. Break: wait for a prompt that the
/// company or a person sent, and the chat stays without its own conversation until the cache of the lent one ends.
#[test]
fn a_chat_that_another_one_started_gets_its_own_conversation_back() -> Outcome {
    let mut case = Case::left()?;
    let own = found(&case.reads())?;
    assert_eq!(case.pass(LATE)?.len(), 1);
    case.turn_of("12:51:10", r#""isMeta":true,"origin":{"kind":"peer"}"#)?;
    assert_eq!(case.pass("2026-12-17T12:51:30Z")?, []);
    assert_eq!(found(&case.reads())?, own);
    assert!(case.stored(WORKER.action)?.exists());
    Ok(())
}

/// Breaks: take a chat that has work, that something keeps, that is not exchanged or whose member has a piece to go to; begin a
/// new conversation in the place of one that is past; or ask for what stands written.
#[test]
fn without_a_free_chat_or_a_need_nothing_moves() -> Outcome {
    let stays = |case: &mut Case, now: &str, why: &str| -> Outcome {
        let talks = (found(&case.stored(WORKER.action)?)?, found(&case.reads())?);
        let ended = case.ended();
        assert_eq!(case.pass(now)?, [], "{why}");
        let after = (found(&case.stored(WORKER.action)?)?, found(&case.reads())?);
        assert_eq!((after, case.ended()), (talks, ended), "{why}");
        Ok(())
    };
    let mut case = Case::left()?;
    case.set(|state| state.free.clear());
    stays(&mut case, LATE, "nobody is free")?;
    assert!(case.duty.waits, "somebody may be in a minute");
    case.set(|state| {
        state.free = vec![READER.session];
        state.keeps = Some("a person typed in it a moment ago".to_owned());
    });
    stays(&mut case, "2026-12-17T12:52:00Z", "a person has it")?;
    case.set(|state| state.keeps = None);
    stays(&mut case, "2026-12-17T13:00:00Z", "the cache ended")?;

    let mut summed = Case::left()?;
    summed.folder.clock().set("2026-12-17T12:01:00Z".parse()?);
    let body = Summed {
        row: "Menu".to_owned(),
        text: "The soup is printed.".to_owned(),
    };
    let worker = session(WORKER.session);
    summed.folder.append("T-0001", &worker, body.into(), None)?;
    stays(&mut summed, LATE, "it is summed up")?;

    let mut others = Case::left()?;
    let set = "for = [\"dev-1\"]\nbegins = \"begins.jsonl\"\n";
    fs::write(others.build.path().join("exchange.toml"), set)?;
    stays(&mut others, LATE, "the reader's chat is not exchanged")?;
    Ok(())
}

/// Nobody was free before the cache ended, so nobody summed the long conversation up. Breaks: begin a new one all the same, and
/// what stood there alone is lost, of another row that it knows too; or go on in the long one though a summary stands of it.
#[test]
fn a_long_conversation_without_a_summary_is_gone_on_with_past_its_cache() -> Outcome {
    const LAMP: &str = "developer/work/T-0001/Lamp";
    for (known, is_summed, goes_on) in [
        (&[WORKER.action][..], false, true),
        (&[WORKER.action], true, false),
        (&[WORKER.action, LAMP], true, true),
    ] {
        let mut case = Case::left_with(known)?;
        let talk = found(&case.stored(WORKER.action)?)?;
        if is_summed {
            case.folder.clock().set("2026-12-17T12:01:00Z".parse()?);
            let body = Summed {
                row: "Menu".to_owned(),
                text: "The soup is printed.".to_owned(),
            };
            let worker = session(WORKER.session);
            case.folder.append("T-0001", &worker, body.into(), None)?;
        }
        case.next(WORKER.action)?;
        assert_eq!(case.pass("2026-12-17T14:00:00Z")?.len(), 1);
        assert_eq!(
            found(&case.file())? == talk,
            goes_on,
            "{known:?} {is_summed}"
        );
    }
    Ok(())
}

/// Breaks: have the author of a change sum up its review; or another role.
#[test]
fn who_wrote_a_change_gets_no_conversation_of_its_review() -> Outcome {
    for (author, asks) in [(WORKER, false), (READER, true)] {
        let mut case = Case::open()?;
        fs::write(case.build.path().join("fresh.toml"), RULE)?;
        case.folder.create("Shop", &session("local_manager"));
        let linked = PrLinked {
            url: pull(REQUEST).into(),
            author: String::new(),
        };
        let author = session(author.session);
        case.folder.append("T-0001", &author, linked.into(), None)?;
        // The review goes to the store as its reader goes on with a row.
        case.next_of(&READER, BELL)?;
        assert_eq!(case.pass(NOW)?.len(), 1);
        case.pass("2026-12-17T12:11:00Z")?;
        case.set(|state| (state.up, state.free) = (true, vec![WORKER.session]));
        let tells = case.pass(LATE)?;
        assert_eq!(!tells.is_empty(), asks, "{tells:?}");
        assert_eq!(case.stored(READER.action)?.exists(), !asks);
    }
    Ok(())
}

/// Break: go by what the author would write alone, and it reads the review of its change, which has its summary or
/// is over, beside a row.
#[test]
fn who_wrote_a_change_gets_no_conversation_that_knows_its_review_too() -> Outcome {
    for (author, merged, asks) in [
        (WORKER, false, false),
        (WORKER, true, false),
        (READER, false, true),
    ] {
        let mut case = Case::open()?;
        fs::write(case.build.path().join("fresh.toml"), RULE)?;
        case.folder.create("Shop", &session("local_manager"));
        let plan = "| task | owner | state |\n|---|---|---|\n| Fee: the price | dev-2 | open |\n";
        fs::write(case.folder.root().join("T-0001/plan.md"), plan)?;
        let linked = PrLinked {
            url: pull(REQUEST).into(),
            author: String::new(),
        };
        let author = session(author.session);
        case.folder.append("T-0001", &author, linked.into(), None)?;
        case.takes(&READER, "Fee")?;
        let known = [READER.action, "developer/work/T-0001/Fee"];
        case.logs(&[holds_line(READER.session, READER.conversation, &known)?])?;
        case.folder.clock().set("2026-12-17T12:01:00Z".parse()?);
        let summed = ActionSummed {
            action: READER.action.to_owned(),
            text: "The door is read.".to_owned(),
        };
        let reader = session(READER.session);
        case.folder.append("T-0001", &reader, summed.into(), None)?;
        if merged {
            let merged = PrSettled {
                url: pull(REQUEST).into(),
                state: PrState::Merged,
            };
            case.folder.append("T-0001", &reader, merged.into(), None)?;
        }
        case.next_of(&READER, BELL)?;
        assert_eq!(case.pass(NOW)?.len(), 1);
        case.pass("2026-12-17T12:11:00Z")?;
        case.set(|state| (state.up, state.free) = (true, vec![WORKER.session]));
        let tells = case.pass(LATE)?;
        assert_eq!(!tells.is_empty(), asks, "{tells:?}");
        assert!(tells.iter().all(|tell| !tell.text.contains(READER.action)));
    }
    Ok(())
}

/// The daemon stops behind each step. Breaks: lose a conversation; begin from the first step again; ask twice once the message
/// is known to be out; or leave the chat without a conversation.
#[test]
fn a_stop_between_two_steps_of_a_loan_loses_nothing() -> Outcome {
    let mut case = Case::left()?;
    let stored = case.stored(WORKER.action)?;
    let (talk, review) = (found(&stored)?, found(&case.reads())?);
    case.set(|state| state.stays = Some("it runs still".to_owned()));
    let tells = case.pass(LATE)?;
    assert!(tells[0].address == TEAM_LEAD && tells[0].text.contains("it runs still"));
    assert_eq!(
        (found(&stored)?, found(&case.reads())?),
        (talk.clone(), review.clone())
    );

    // Behind the first move: no conversation lies in the chat.
    let own = stored
        .ancestors()
        .find(|folder| folder.join(".loans").is_dir());
    let own = own.ok_or("the loans")?.join(".loans");
    let own = own.join(format!("{}.jsonl", READER.session));
    fs::rename(case.reads(), &own)?;
    case.set(|state| (state.stays, state.up) = (None, false));
    let asks = case.pass("2026-12-17T12:52:00Z")?;
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        (found(&case.reads())?, found(&own)?),
        (talk, review.clone())
    );

    // The message is not known to be out.
    case.told = Told::default();
    assert_eq!(case.pass("2026-12-17T12:53:00Z")?, asks);
    assert_eq!(case.pass("2026-12-17T12:54:00Z")?, []);

    // On the way back: the lent one lies in the store again, or the other one in the chat too.
    case.turn("12:54:10")?;
    case.set(|state| state.stays = Some("another one came up".to_owned()));
    let tells = case.pass("2026-12-17T12:55:00Z")?;
    assert_eq!(tells[0].address, TEAM_LEAD, "{tells:?}");
    let summed = found(&case.reads())?;
    fs::rename(case.reads(), &stored)?;
    case.set(|state| (state.stays, state.up) = (None, false));
    assert_eq!(case.pass("2026-12-17T12:56:00Z")?, []);
    assert_eq!((found(&stored)?, found(&case.reads())?), (summed, review));
    assert!(!own.exists() && !case.lets()?);
    let roster = case.folder.store().reading().roster()?;
    let known = roster.known_to(READER.session, READER.conversation);
    assert_eq!(known, [READER.action()], "its own one never left it");
    Ok(())
}

/// Breaks: begin an empty conversation for whoever takes the row while the chat of another member has the one that knows it; or
/// move the chat that has it to its next piece before its own conversation is back.
#[test]
fn who_takes_the_row_meanwhile_waits_for_its_conversation() -> Outcome {
    for taker in [WORKER, READER] {
        let mut case = Case::left()?;
        let review = found(&case.reads())?;
        assert_eq!(case.pass(LATE)?.len(), 1);
        case.turn("12:51:10")?;
        case.next_of(&taker, WORKER.action)?;
        case.set(|state| state.keeps = Some("a turn runs in it".to_owned()));
        assert_eq!(case.pass("2026-12-17T12:52:00Z")?, [], "{}", taker.name);
        case.set(|state| state.keeps = None);
        assert_eq!(case.pass("2026-12-17T12:53:00Z")?, [], "{}", taker.name);
        assert_eq!(found(&case.reads())?, review);
        let tells = case.pass("2026-12-17T12:54:00Z")?;
        assert_eq!(tells[0].address, taker.session, "{tells:?}");
        let goes_on = taker.transcript(&Home::at(case.home.path()));
        assert!(fs::read_to_string(goes_on)?.contains("12:51:10"));
    }
    Ok(())
}

/// Break: leave a stored conversation to a chat that goes on in it and is at work still, and its cache ends without a summary.
#[test]
fn a_conversation_that_a_busy_chat_goes_on_in_is_summed_up_elsewhere() -> Outcome {
    let mut case = Case::left()?;
    case.next(WORKER.action)?;
    case.set(|state| {
        state.keeps = Some("a turn runs in it".to_owned());
        state.kept = Some(WORKER.session);
    });
    let tells = case.pass(LATE)?;
    let told: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(told, [READER.session]);
    Ok(())
}

/// Break: take a member at rest for a free one, whom no message wakes: the conversation lies in its chat until its cache is over.
#[test]
fn a_member_at_rest_gets_no_conversation() -> Outcome {
    for (free, asked) in [
        (vec![WORKER.session, READER.session], Some(READER.session)),
        (vec![WORKER.session], None),
    ] {
        let mut case = Case::left()?;
        let rest = Change::Rest(Rest {
            at: "2026-12-17T12:12:00+00:00".parse()?,
            name: WORKER.name.to_owned(),
            by: "local_manager".to_owned(),
            why: "little is left".to_owned(),
            size: None,
        });
        case.logs(&[rest.line()?])?;
        case.set(|state| state.free = free);
        let tells = case.pass(LATE)?;
        let told: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
        assert_eq!(told, Vec::from_iter(asked));
    }
    Ok(())
}

/// The message about what the chat read did not go out. Break: date the way back anew, which ends each stop that a person gave
/// the chat since.
#[test]
fn a_way_back_that_is_told_again_is_dated_once() -> Outcome {
    let mut case = Case::left()?;
    assert_eq!(case.pass(LATE)?.len(), 1);
    case.turn("12:52:10")?;
    case.set(|state| state.read = MESSAGE.parse().into_iter().collect());
    let laid = |case: &Case| -> Outcome<_> {
        let roster = case.folder.store().reading().roster()?;
        Ok(roster.laid.get(READER.session).copied())
    };
    let told = case.told.clone();
    assert_eq!(case.pass("2026-12-17T12:53:00Z")?.len(), 1);
    let first = laid(&case)?;
    // A person stops the chat at 12:53:30, and the message is told again.
    case.told = told;
    assert_eq!(case.pass("2026-12-17T12:54:00Z")?.len(), 1);
    assert_eq!(laid(&case)?, first);
    Ok(())
}

/// Another chat's conversation of the same action comes to the store meanwhile. Break: refuse the way back for it, and the
/// reader's chat has no conversation; or lose the older one.
#[test]
fn an_older_one_that_came_meanwhile_makes_room_for_the_lent_one() -> Outcome {
    let mut case = Case::left()?;
    let stored = case.stored(WORKER.action)?;
    let (talk, review) = (found(&stored)?, found(&case.reads())?);
    assert_eq!(case.pass(LATE)?.len(), 1);
    case.turn("12:51:10")?;
    fs::write(&stored, "an older one")?;
    assert_eq!(case.pass("2026-12-17T12:52:00Z")?, []);
    assert_eq!(found(&case.reads())?, review);
    assert_eq!(found(&stored)?.1, talk.1);
    let beside = fs::read_dir(stored.parent().ok_or("a folder")?)?;
    let beside = beside.collect::<Result<Vec<_>, _>>()?;
    let mut texts = beside
        .iter()
        .filter_map(|file| fs::read_to_string(file.path()).ok());
    assert!(texts.any(|text| text == "an older one"));
    Ok(())
}

/// A person types into the chat while the lent conversation lies there, and what tells of it does not go out at first. Breaks:
/// bring the chat's own conversation back without a word of it; name what no person typed; leave out how the lent one is found
/// once it left the store; or forget it once that one lies in the store, or left it.
#[test]
fn what_a_person_typed_meanwhile_is_told_with_its_conversation() -> Outcome {
    for read in [None, Some(MESSAGE)] {
        let mut case = Case::left()?;
        let stored = case.stored(WORKER.action)?;
        assert_eq!(case.pass(LATE)?.len(), 1);
        case.turn("12:51:10")?;
        let mut file = OpenOptions::new().append(true).open(case.reads())?;
        writeln!(
            file,
            r#"{{"type":"user","uuid":"h","timestamp":"2026-12-17T12:52:10Z","origin":{{"kind":"human"}},"message":{{"content":"Salt it less."}}}}"#
        )?;
        case.set(|state| state.read = read.iter().flat_map(|id| id.parse()).collect());
        let told = case.told.clone();
        let tells = case.pass("2026-12-17T12:53:00Z")?;
        let [tell] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert_eq!(tell.address, READER.session);
        let place = stored.display().to_string();
        let finds = format!("`co action {}`", WORKER.action);
        for named in ["12:52:10", &place, &finds] {
            assert!(tell.text.contains(named), "{named}: {}", tell.text);
        }
        assert!(!tell.text.contains("12:51:10"), "{}", tell.text);
        assert!(!tell.text.contains("Salt"), "{}", tell.text);
        assert_eq!(tell.text.contains(MESSAGE), read.is_some());

        fs::remove_file(&stored)?;
        case.told = told;
        assert_eq!(case.pass("2026-12-17T12:54:00Z")?, tells);
        assert_eq!(case.pass("2026-12-17T12:55:00Z")?, []);
    }
    Ok(())
}
