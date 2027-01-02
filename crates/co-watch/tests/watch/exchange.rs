//! A chat goes on with its next piece in the conversation of that piece.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    At,
    Build,
    Home,
    LookLater,
    Refusal,
    TEAM_LEAD,
    TakeSaid,
    Taken,
    daemon::StoreId,
};
use co_fixtures::{
    tasks::{
        HEAD,
        TaskFolder,
        linked,
        session,
    },
    two_chats::{
        Chat,
        READER,
        WORKER,
        staff_log,
    },
};
use co_messages::{
    envelope::Received,
    messages::record::MessageId,
    msg::notices::About,
};
use co_session::shown::ShownCall;
use co_store::{
    action::{
        Act,
        Action,
    },
    assignments::Room,
    exchanges::Exchanges,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Holds,
        Laid,
        Roster,
    },
};
use co_watch::{
    conversations::{
        Conversations,
        exchange::{
            Came,
            Chats,
            Crowded,
            Exchange,
            Kept,
            LaidCalls,
            Laying,
            Marks,
            Next,
            Opened,
            Opens,
            Told,
        },
    },
    duty::{
        Duty as _,
        Tell,
        news::Bell,
    },
};
use jiff::Timestamp;
use serde::Deserialize;
use tempfile::TempDir;

mod lending;
mod old;
mod research;
mod stirs;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What the settings' sample begins a conversation as.
const BEGINS: &str =
    r#"{"type":"user","sessionId":"{conversation}","cwd":"{cwd}","timestamp":"{at}"}"#;
/// The folder that the worker's process was started in.
const FOLDER: &str = "/work/dev-1";
const NOW: &str = "2026-12-17T12:10:00Z";
/// What the worker read since its take.
const MESSAGE: &str = "M-0007";

/// The chats as a test sets them.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    next: Vec<Next>,
    keeps: Option<Kept>,
    /// The one chat that `keeps` is of; none where it is of each.
    kept: Option<&'static str>,
    /// The chat of which nobody can read what keeps it.
    unread: Option<&'static str>,
    /// Why no process ends.
    stays: Option<String>,
    up: bool,
    /// What the chat's process says that it runs; else what the fixtures have it run.
    live: Option<String>,
    /// Whether its record is corrected just before it is awaited.
    corrected: bool,
    /// What the processes of chats beside it run.
    others: Vec<String>,
    /// How often processes were ended.
    ended: usize,
    /// The chats that the last pass could begin an exchange with.
    begin: Vec<&'static str>,
    /// The chats with nothing to do.
    free: Vec<&'static str>,
    /// What a chat read while another conversation lay there.
    read: Vec<MessageId>,
    /// What opens a review; none where it is refused.
    opens: Option<Vec<ShownCall>>,
    /// What opens a row.
    row: Vec<ShownCall>,
    /// That the review does not fit.
    crowded: Option<Crowded>,
    /// What the chat of a row has still to run.
    left: Vec<String>,
    /// The command that prints the code of a row's files.
    code: Option<String>,
    /// Whether a process of the chat comes up while its review is opened.
    comes_up: bool,
    /// Where the moves under way stand, for an opening that looks there.
    moves: Option<PathBuf>,
    /// What the move of the chat said while its review was opened.
    opening: Option<String>,
    /// The conversations that have their review, each with the length of its transcript.
    has: Vec<(String, u64)>,
    /// The parts that were written down.
    parts: Vec<String>,
    /// Whether the daemon stops before it writes down what a conversation has.
    stops: bool,
}

impl Opens for Fake {
    fn opens(&self, came: Came<'_>) -> Result<Opened, Refusal> {
        if !matches!(came.action.act, Act::Review { .. }) {
            let state = self.0.lock().expect("no panic");
            return Ok(Opened {
                calls: state.row.clone(),
                left: state.left.clone(),
                marks: Marks {
                    code: state.code.clone(),
                    ..Marks::default()
                },
                ..Opened::default()
            });
        }
        let mut state = self.0.lock().expect("no panic");
        let calls = state.opens.clone();
        let calls = calls.ok_or_else(|| Refusal::new("somebody else has it"))?;
        state.up = state.comes_up;
        let moves = state.moves.as_ref();
        let there = moves.map(|moves| moves.join(format!("{}.json", came.session)));
        let there = there.map(fs::read_to_string).transpose();
        state.opening = there.map_err(Refusal::of)?;
        let marks = Marks {
            parts: calls.iter().map(|call| call.printed.clone()).collect(),
            head: Some(HEAD.parse().map_err(Refusal::of)?),
            ..Marks::default()
        };
        Ok(Opened {
            calls,
            marks,
            crowded: state.crowded.clone(),
            ..Opened::default()
        })
    }

    fn lands(&self, came: Came<'_>, laid: &LaidCalls) -> Result<(), Refusal> {
        let mut state = self.0.lock().expect("no panic");
        if state.stops {
            return Err(Refusal::new("the daemon stopped"));
        }
        state.has.push((came.conversation.to_owned(), laid.length));
        state.parts.extend(laid.marks.parts.iter().cloned());
        Ok(())
    }
}

impl Chats for Fake {
    fn next(
        &self,
        _: &BTreeMap<String, Action>,
        begins: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        let both = [WORKER, READER].map(|chat| chat.session);
        let begin = both.into_iter().filter(|one| begins(one)).collect();
        let mut state = self.0.lock().expect("no panic");
        state.begin = begin;
        Ok(state.next.clone())
    }

    fn keeps(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        let state = self.0.lock().expect("no panic");
        if state.unread == Some(session) {
            return Err(Refusal::new("its record does not read"));
        }
        let is_kept = state.kept.is_none_or(|kept| kept == session);
        Ok(state.keeps.clone().filter(|_| is_kept))
    }

    fn awaits(&self, _: &str) -> Result<(), Refusal> {
        let mut state = self.0.lock().expect("no panic");
        if state.corrected {
            state.live = None;
        }
        Ok(())
    }

    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        let state = self.0.lock().expect("no panic");
        let own = [WORKER, READER]
            .into_iter()
            .find(|chat| chat.session == session);
        let own = own.map(|chat| chat.conversation.to_owned());
        Ok(state.live.clone().or(own).filter(|_| state.up))
    }

    fn folder(&self, _: &str) -> Result<Option<String>, Refusal> {
        let up = self.0.lock().expect("no panic").up;
        Ok(up.then(|| FOLDER.to_owned()))
    }

    fn is_live(&self, conversation: &str) -> Result<bool, Refusal> {
        let state = self.0.lock().expect("no panic");
        Ok(state.others.iter().any(|one| one == conversation))
    }

    fn free(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        let state = self.0.lock().expect("no panic");
        Ok(state.free.iter().map(|one| (*one).to_owned()).collect())
    }

    fn read_since(&self, _: &str, _: At) -> Result<Vec<MessageId>, Refusal> {
        Ok(self.0.lock().expect("no panic").read.clone())
    }

    fn messages(&self, _: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        Ok(Vec::new())
    }

    fn runs(&self, _: &str) -> Result<bool, Refusal> {
        Ok(self.0.lock().expect("no panic").up)
    }

    fn end(&self, _: &str) -> Result<(), Refusal> {
        let mut state = self.0.lock().expect("no panic");
        if let Some(why) = &state.stays {
            return Err(Refusal::new(why.clone()));
        }
        state.up = false;
        state.ended += 1;
        Ok(())
    }
}

/// Two chats of one role, whose members the settings name.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    build: TempDir,
    chats: Fake,
    duty: Exchange<Fake>,
    told: Told,
}

impl Case {
    fn open() -> Outcome<Case> {
        let (folder, home, build) =
            (TaskFolder::open(), TempDir::new()?, TempDir::new()?);
        fs::write(
            build.path().join("exchange.toml"),
            "for = [\"developer\"]\nbegins = \"begins.jsonl\"\n",
        )?;
        fs::write(build.path().join("begins.jsonl"), BEGINS)?;
        let at = Home::at(home.path());
        let mut lines: Vec<String> = staff_log().lines().map(str::to_owned).collect();
        for chat in [WORKER, READER] {
            chat.talk(&at)?;
            let began = Change::Began(Began {
                at: "2026-12-17T09:30:00+00:00".parse()?,
                session: chat.session.to_owned(),
                conversation: chat.conversation.to_owned(),
                empty: true,
            });
            lines.push(began.line()?);
        }
        folder
            .store()
            .write(|write| write.add_lines("staff", &lines, "staff"))?;
        let chats = Fake::default();
        let duty = Exchange {
            store: Arc::clone(folder.shared()),
            id: StoreId::of(home.path())?,
            home: at,
            build: Build::at(build.path()),
            chats: chats.clone(),
            opens: Box::new(chats.clone()),
            noted: vec!["co/seen"],
            rung: Bell::hung().1,
            waits: false,
            looks_at: None,
        };
        Ok(Case {
            folder,
            home,
            build,
            chats,
            duty,
            told: Told::default(),
        })
    }

    fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.chats.0.lock().expect("no panic"));
    }

    /// The worker's chat goes on with `action`, and its process runs.
    fn next(&self, action: &str) -> Outcome {
        self.next_of(&WORKER, action)
    }

    /// The same of `chat`.
    fn next_of(&self, chat: &Chat, action: &str) -> Outcome {
        let action: Action = action.parse()?;
        let read: Vec<MessageId> = vec![MESSAGE.parse()?];
        self.set(|state| {
            state.up = true;
            state.next = vec![Next {
                session: chat.session.to_owned(),
                action,
                room: Room::Any,
                read,
            }];
        });
        Ok(())
    }

    /// One pass at `now`. What was told of is no news any more, as in the members' own store.
    fn pass(&mut self, now: &str) -> Outcome<Vec<Tell>> {
        let tells = self.duty.pass(&mut self.told, now.parse()?)?;
        if tells.iter().any(|tell| tell.address != TEAM_LEAD) {
            self.set(|state| state.next.clear());
        }
        Ok(tells)
    }

    /// Where the worker's chat reads its conversation.
    fn file(&self) -> PathBuf {
        WORKER.transcript(&Home::at(self.home.path()))
    }

    fn stored(&self, action: &str) -> Outcome<PathBuf> {
        let home = Home::at(self.home.path());
        let id = StoreId::of(self.home.path())?;
        let build = Build::at(self.build.path());
        Ok(Conversations::of(&home, &id, &build)?.stored(&action.parse()?))
    }

    /// Whether the exchange of the worker's chat began and does not end.
    fn is_under_way(&self) -> Outcome<bool> {
        let home = Home::at(self.home.path());
        let id = StoreId::of(self.home.path())?;
        let conversations = Conversations::of(&home, &id, &Build::at(self.build.path()))?;
        let roster = self.folder.store().reading().roster()?;
        Ok(conversations.is_under_way(&roster, WORKER.session)?)
    }

    /// What the worker's conversation knows by the staff log.
    fn knows(&self) -> Outcome<Vec<String>> {
        let roster = self.folder.store().reading().roster()?;
        let known = roster.known_to(WORKER.session, WORKER.conversation);
        Ok(known.iter().map(Action::to_string).collect())
    }
}

/// The file at a path by its text and by what the disk knows it as.
fn found(path: &Path) -> Outcome<(String, u64)> {
    Ok((fs::read_to_string(path)?, fs::metadata(path)?.ino()))
}

const BELL: &str = "developer/work/T-0001/Bell";
/// What a new conversation begins with, by a line that others can follow.
const NAMED_BEGINS: &str = r#"{"type":"user","uuid":"b-1","sessionId":"{conversation}","cwd":"{cwd}","timestamp":"{at}"}"#;
/// A review that the worker comes to.
const READS: &str = "developer/review/acme/shop#7";

/// The worker begins a new row, and goes back to the first one. Breaks: copy a conversation; lay it under another name; leave
/// the staff log without what the chat knows now; start the chat twice, or before its conversation lies there; forget which
/// conversation a row had; or have the new one pass for having read what the first did.
#[test]
fn a_chat_goes_to_a_new_row_and_comes_back() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    let seen = case.duty.home.cache("co/seen").join(WORKER.conversation);
    fs::write(&seen, "what it read")?;
    case.next(BELL)?;
    let tells = case.pass(NOW)?;
    assert!(!seen.exists(), "the new one read nothing");
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(
        (tell.address.as_str(), tell.notice),
        (WORKER.session, false)
    );
    assert_eq!(tell.on, About::Call(BELL.parse()?), "it lies at the row");
    assert!(
        tell.text.starts_with("You are dev-1, developer. ")
            && tell.text.contains("`co take T-0001 Bell`"),
        "{}",
        tell.text
    );
    assert_eq!(found(&case.stored(WORKER.action)?)?, talk);
    let begins = BEGINS
        .replace("{conversation}", WORKER.conversation)
        .replace("{cwd}", FOLDER)
        .replace("{at}", "2026-12-17T12:10:00.000Z");
    assert_eq!(fs::read_to_string(case.file())?, begins);
    assert_eq!(case.knows()?, [BELL]);
    let roster = case.folder.store().reading().roster()?;
    let begun =
        |action: &str| -> Outcome<bool> { Ok(roster.content(&action.parse()?).1) };
    assert!(begun(BELL)? && !begun(WORKER.action)?);
    assert_eq!(case.pass("2026-12-17T12:11:00Z")?, []);

    case.next(WORKER.action)?;
    assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1);
    assert_eq!(found(&case.file())?, talk);
    assert_eq!(fs::read_to_string(&seen)?, "what it read");
    assert_eq!(fs::read_to_string(case.stored(BELL)?)?, begins);
    assert!(!case.stored(WORKER.action)?.exists());
    assert_eq!(case.knows()?, [WORKER.action]);
    assert_eq!(case.pass("2026-12-17T12:21:00Z")?, []);
    let ended = case.chats.0.lock().expect("no panic").ended;
    assert_eq!(ended, 2);
    Ok(())
}

/// A line of a conversation, as far as a review that is laid there shows.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lies {
    uuid: Option<String>,
    parent_uuid: Option<String>,
    session_id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// A chat comes to a review, leaves it for a row and comes back. Breaks: start the chat without the review; lay it over what
/// stands there; hang it on no line; put its text into the message, which is read as an order; name the take again though it
/// was run; leave out the command that reads the code under review; or leave unsaid what the conversation has.
#[test]
fn a_chat_that_comes_to_a_review_has_it_before_its_first_call() -> Outcome {
    let mut case = Case::open()?;
    fs::write(case.build.path().join("begins.jsonl"), NAMED_BEGINS)?;
    let shown = |command: &str, printed: &str| ShownCall {
        command: command.to_owned(),
        printed: printed.to_owned(),
    };
    let words = "a stranger's \"words\"\nin two lines";
    let first = vec![
        shown("co pr take", words),
        shown("co pr take --part 2", "the form"),
    ];
    case.set(|state| state.opens = Some(first));
    case.next(READS)?;
    let tells = case.pass(NOW)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert!(tell.text.contains("was run for you"), "{}", tell.text);
    let code = format!("@{HEAD} <name, file:lines or text>…`");
    assert!(tell.text.contains(&code), "{}", tell.text);
    assert!(!tell.text.contains("stranger"), "{}", tell.text);
    let there = fs::read_to_string(case.file())?;
    let lines = |text: &str| -> Outcome<Vec<Lies>> {
        Ok(text
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?)
    };
    let lies = lines(&there)?;
    let kinds: Vec<Option<&str>> = lies.iter().map(|line| line.kind.as_deref()).collect();
    let [call, result] = [Some("assistant"), Some("user")];
    assert_eq!(kinds, [result, call, result, call, result]);
    for two in lies.windows(2) {
        assert_eq!(two[1].parent_uuid, two[0].uuid, "{two:?}");
        assert_eq!(two[1].session_id.as_deref(), Some(WORKER.conversation));
    }
    assert!(there.contains(&serde_json::to_string(words)?), "{there}");
    let has = |case: &Case| case.chats.0.lock().expect("no panic").has.clone();
    let long = |text: &str| -> Outcome<u64> { Ok(text.len().try_into()?) };
    assert_eq!(
        has(&case),
        [(WORKER.conversation.to_owned(), long(&there)?)]
    );
    assert_eq!(case.pass("2026-12-17T12:11:00Z")?, []);

    case.next(BELL)?;
    assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1);
    assert!(!fs::read_to_string(case.file())?.contains("stranger"));
    case.set(|state| state.opens = Some(vec![shown("co pr take", "what is new")]));
    case.next(READS)?;
    assert_eq!(case.pass("2026-12-17T12:30:00Z")?.len(), 1);
    let back = fs::read_to_string(case.file())?;
    let new = back
        .strip_prefix(&there)
        .ok_or("what stood there stands first")?;
    assert!(new.contains("what is new"), "{new}");
    let added = lines(new)?;
    assert_eq!(
        added[0].parent_uuid,
        lies.last().and_then(|last| last.uuid.clone())
    );
    assert_eq!(has(&case).len(), 2);
    Ok(())
}

/// Breaks: start the reader without a word; tell nobody who leads the task; call a review too large that would fit alone; or give a
/// number of tokens that nobody counted.
#[test]
fn a_review_that_does_not_fit_is_told_to_its_reader_and_its_lead() -> Outcome {
    let shown = ShownCall {
        command: "co pr take".to_owned(),
        printed: "the change".to_owned(),
    };
    let too_large = "takes 759144 tokens, beside 45000 tokens that stood in the chat before. It is too large by itself";
    let full = "takes 200000 tokens, beside 450000 tokens that stood in the chat before. It would fit alone";
    let uncounted = "takes 1719780 characters, beside what each chat begins with. How many tokens those are was not counted";
    for (laid, held, says) in [
        (Laying::Tokens(759_144), Some(45_000), too_large),
        (Laying::Tokens(200_000), Some(450_000), full),
        (Laying::Characters(1_719_780), None, uncounted),
    ] {
        let mut case = Case::open()?;
        case.set(|state| {
            state.opens = Some(vec![shown.clone()]);
            state.crowded = Some(Crowded {
                laid,
                held,
                most: 600_000,
                kinds: vec![("Its tests and test data".to_owned(), 77)],
            });
        });
        fs::write(case.build.path().join("begins.jsonl"), NAMED_BEGINS)?;
        for file in ["limits.toml", "routing.toml"] {
            let settings = case.folder.build().path().join(file);
            fs::copy(settings, case.build.path().join(file))?;
        }
        let task = case.folder.staffed();
        let link = linked("https://github.com/acme/shop/pull/7");
        case.folder
            .append(&task.id, &session(WORKER.session), link, None)?;
        case.next(READS)?;
        let tells = case.pass(NOW)?;
        let [reader, lead] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert!(!reader.notice && lead.notice, "{tells:?}");
        for tell in [reader, lead] {
            assert!(tell.text.contains(says), "{}", tell.text);
            assert!(
                tell.text.contains("Its tests and test data (77%)")
                    && tell.text.contains("before it holds 600000"),
                "{}",
                tell.text
            );
        }
    }
    Ok(())
}

/// Breaks: leave a reader whose conversation knows the review to take it again by hand; lay it while the process runs, which reads
/// nothing of it; or end a person's stop by it.
#[test]
fn a_reader_who_comes_back_finds_what_is_new_in_its_own_conversation() -> Outcome {
    let mut case = Case::open()?;
    fs::write(case.build.path().join("begins.jsonl"), NAMED_BEGINS)?;
    let shown = |printed: &str| {
        Some(vec![ShownCall {
            command: "co pr take".to_owned(),
            printed: printed.to_owned(),
        }])
    };
    case.set(|state| state.opens = shown("the change"));
    case.next(READS)?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    assert_eq!(case.pass("2026-12-17T12:11:00Z")?, []);
    let before = fs::read_to_string(case.file())?;
    let laid = case.folder.store().reading().roster()?.laid.clone();

    case.set(|state| state.opens = shown("what is new"));
    case.next(READS)?;
    let tells = case.pass("2026-12-17T12:30:00Z")?;
    assert_eq!(tells.len(), 1);
    assert!(tells[0].text.contains("was run for you"), "{tells:?}");
    let after = fs::read_to_string(case.file())?;
    let new = after
        .strip_prefix(&before)
        .ok_or("what stood there stands first")?;
    assert!(new.contains("what is new"), "{new}");
    assert_eq!(case.folder.store().reading().roster()?.laid, laid);
    Ok(())
}

/// A chat comes to a row, once with its rules alone and once with its take and its request too. Breaks: start it without them; put
/// their text into the message, which is read as an order; name a command as run that was not, or none that was; or leave unsaid
/// what is still to run, or the command that prints the code of its files, also behind a stop.
#[test]
fn a_chat_that_comes_to_a_row_is_told_what_was_run_for_it() -> Outcome {
    let rules = "cat ~/rust/SKILL.md";
    let (take, stands) = ("co take T-0001 Bell", "co pr state acme/shop#7");
    let ran = format!("`{take}`, `{stands}` was run for you");
    let prints = format!("`{take}` prints");
    let unknown = "co pr state acme/shop#8";
    let code = "`co code --at acme/shop@HEAD bell.rs`";
    for (commands, says) in [(&[rules][..], &prints), (&[rules, take, stands], &ran)] {
        let mut case = Case::open()?;
        fs::write(case.build.path().join("begins.jsonl"), NAMED_BEGINS)?;
        let calls = commands.iter().map(|command| ShownCall {
            command: (*command).to_owned(),
            printed: format!("a stranger's words of {command}"),
        });
        let calls: Vec<ShownCall> = calls.collect();
        case.set(|state| {
            (state.row, state.left) = (calls, vec![unknown.to_owned()]);
            state.code = commands.contains(&take).then(|| code.to_owned());
        });
        case.next(BELL)?;
        let tells = case.pass(NOW)?;
        // Before it knows that its message is out, the daemon stops.
        case.told = Told::default();
        let again = case.pass("2026-12-17T12:11:00Z")?;
        for told in [&tells, &again] {
            let [tell] = &told[..] else {
                return Err(format!("{told:?}").into());
            };
            assert!(tell.text.contains(says), "{}", tell.text);
            let is_left = tell
                .text
                .contains(&format!("`{unknown}` prints was not known"));
            assert_eq!(is_left, commands.contains(&take), "{}", tell.text);
            let has_code = tell
                .text
                .contains(&format!("the code of its files: {code}"));
            assert_eq!(has_code, commands.contains(&take), "{}", tell.text);
            assert!(!tell.text.contains("stranger"), "{}", tell.text);
        }
        let there = fs::read_to_string(case.file())?;
        for command in commands {
            let printed = format!("a stranger's words of {command}");
            assert_eq!(there.matches(&printed).count(), 1, "{there}");
        }
    }
    Ok(())
}

/// Two chats go on at once, one with a review and the other with a row or a review too. Breaks: have the message of a chat that is ready
/// wait for what is read for another one's review; or leave the review behind it for a later minute.
#[test]
fn a_chat_that_is_ready_starts_before_a_review_is_read() -> Outcome {
    let now = NOW.parse()?;
    for (first, second) in [(READS, BELL), (READS, "developer/review/acme/shop#8")] {
        let mut case = Case::open()?;
        let mut all = Vec::new();
        for (chat, action) in [(WORKER, first), (READER, second)] {
            case.next_of(&chat, action)?;
            case.set(|state| all.append(&mut state.next));
        }
        case.set(|state| state.next = all);
        let mut told = Vec::new();
        for _ in 0..2 {
            let tells = case.duty.pass(&mut case.told, now)?;
            let [tell] = &tells[..] else {
                return Err(format!("{tells:?}").into());
            };
            case.set(|state| {
                state.next.retain(|next| next.session != tell.address);
                // The process of the other chat runs still.
                state.up = true;
            });
            told.push(tell.address.clone());
            let left = 2 - told.len();
            assert_eq!(case.duty.next(now) == Some(now), left > 0, "{told:?}");
        }
        if second == BELL {
            assert_eq!(told, [READER.session, WORKER.session], "the row goes first");
        }
        assert_eq!(BTreeSet::from_iter(told).len(), 2);
    }
    Ok(())
}

/// Breaks: lose the chat to a take that is refused, or tell it that a review stands there which does not.
#[test]
fn a_review_that_is_not_opened_is_taken_by_its_reader() -> Outcome {
    let mut case = Case::open()?;
    case.next(READS)?;
    let tells = case.pass(NOW)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, WORKER.session);
    assert!(
        tell.text.contains("prints what you read of it"),
        "{}",
        tell.text
    );
    assert_eq!(fs::read_to_string(case.file())?.lines().count(), 1);
    Ok(())
}

/// What starts chats leaves one alone while its review is read for it. Breaks: start it meanwhile, and its reader takes the
/// review by hand; or hold the message back that starts it once the review lies there, or nothing could be read of it.
#[test]
fn a_chat_is_left_alone_while_its_review_is_opened() -> Outcome {
    for reads in [true, false] {
        let mut case = Case::open()?;
        fs::write(case.build.path().join("begins.jsonl"), NAMED_BEGINS)?;
        let id = StoreId::of(case.home.path())?;
        let state = Home::at(case.home.path()).state_dir(&id);
        let call = ShownCall {
            command: "co pr take".to_owned(),
            printed: "the change".to_owned(),
        };
        case.set(|chats| {
            chats.opens = Some(if reads { vec![call] } else { Vec::new() });
            chats.moves = Some(state.join("conversations/.moves"));
        });
        case.next(READS)?;
        assert_eq!(case.pass(NOW)?.len(), 1);
        let opening = case.chats.0.lock().expect("no panic").opening.clone();
        let opening = opening.ok_or("it was not opened")?;
        assert!(opening.contains(r#""opens":true"#), "{opening}");
        assert!(!case.is_under_way()?, "the message starts it now");
        let there = fs::read_to_string(case.file())?;
        assert_eq!(there.contains("the change"), reads);
    }
    Ok(())
}

/// A process of the chat comes up while the daemon takes the review. Break: write down that the chat has what was not laid.
#[test]
fn a_review_that_is_not_laid_is_written_down_for_nobody() -> Outcome {
    let mut case = Case::open()?;
    let call = ShownCall {
        command: "co pr take".to_owned(),
        printed: "what a stranger wrote".to_owned(),
    };
    case.set(|state| {
        state.opens = Some(vec![call]);
        state.comes_up = true;
    });
    case.next(READS)?;
    let tells = case.pass(NOW)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert!(
        tell.text.contains("prints what you read of it"),
        "{}",
        tell.text
    );
    assert!(!fs::read_to_string(case.file())?.contains("stranger"));
    assert_eq!(case.chats.0.lock().expect("no panic").has, []);
    Ok(())
}

/// The daemon stops once the review stands in the chat. Break: leave it unwritten that the chat has it, and its reader's next
/// take prints all of it again; or take the review once more to know it.
#[test]
fn a_stop_behind_a_laid_review_leaves_it_written_down() -> Outcome {
    let mut case = Case::open()?;
    fs::write(case.build.path().join("begins.jsonl"), NAMED_BEGINS)?;
    let call = ShownCall {
        command: "co pr take".to_owned(),
        printed: "the change".to_owned(),
    };
    case.set(|state| {
        state.opens = Some(vec![call]);
        state.stops = true;
    });
    case.next(READS)?;
    case.pass(NOW)?;
    let there = fs::read_to_string(case.file())?;
    assert!(there.contains("the change"));

    case.told = Told::default();
    case.set(|state| (state.stops, state.opens) = (false, None));
    let tells = case.pass("2026-12-17T12:11:00Z")?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert!(tell.text.contains("was run for you"), "{}", tell.text);
    assert_eq!(fs::read_to_string(case.file())?, there);
    let state = case.chats.0.lock().expect("no panic");
    let length = there.len().try_into()?;
    assert_eq!(state.has, [(WORKER.conversation.to_owned(), length)]);
    assert_eq!(state.parts, ["the change"]);
    Ok(())
}

/// The daemon stops behind each step, and the next one goes on from there. Breaks: begin again from the first step, lose the
/// conversation that lies in no chat, take the exchange for over once the log has it, or tell the lead of the same thing at each
/// pass.
#[test]
fn a_stop_between_two_steps_loses_nothing() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.set(|state| state.stays = Some("it runs still".to_owned()));
    let tells = case.pass(NOW)?;
    assert!(tells[0].address == "team-lead" && tells[0].text.contains("it runs still"));
    assert!(
        case.is_under_way()?,
        "it began, and the chat runs what it was to leave"
    );
    assert_eq!(found(&case.file())?, talk);
    assert_eq!(case.pass(NOW)?, [], "the lead knows");

    // Behind the first move: the conversation lies in the store, and the log does not say so.
    let stored = case.stored(WORKER.action)?;
    fs::create_dir_all(stored.parent().ok_or("a folder")?)?;
    fs::rename(case.file(), &stored)?;
    case.set(|state| state.stays = Some("another one came up".to_owned()));
    let tells = case.pass(NOW)?;
    assert!(tells[0].text.contains("another one came up"), "{tells:?}");

    // Behind the line in the log: no conversation lies in the chat.
    assert_eq!(case.knows()?, [BELL]);
    assert!(!case.file().exists());
    assert!(case.is_under_way()?, "a wake now would begin another one");
    case.set(|state| (state.stays, state.next) = (None, Vec::new()));
    case.told = Told::default();
    let tells = case.pass("2026-12-17T12:15:00Z")?;
    assert_eq!(tells[0].address, WORKER.session);
    let begun = found(&case.file())?;
    assert!(!case.is_under_way()?, "it lies there");
    assert_eq!(found(&stored)?, talk);
    let ended = case.chats.0.lock().expect("no panic").ended;
    assert_eq!(ended, 1, "the one that came up in between");

    // Behind the last move: the message that starts the chat is not known to be out.
    case.told = Told::default();
    assert_eq!(case.pass("2026-12-17T12:16:00Z")?, tells);
    assert_eq!((found(&case.file())?, found(&stored)?), (begun, talk));
    assert_eq!(case.pass("2026-12-17T12:17:00Z")?, []);
    Ok(())
}

/// Another member takes the row that the worker left. Breaks: begin a new conversation where one is kept, leave a copy of it, or
/// lose the one that the other member's chat ran.
#[test]
fn another_member_goes_on_in_the_conversation_of_the_row() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.pass(NOW)?;
    let bell = found(&case.file())?;

    let file = READER.transcript(&Home::at(case.home.path()));
    let review = found(&file)?;
    case.next_of(&READER, WORKER.action)?;
    let tells = case.pass("2026-12-17T12:20:00Z")?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, READER.session);
    let who = format!("You are {}, ", READER.name);
    assert!(tell.text.starts_with(&who), "{}", tell.text);
    assert_eq!(found(&file)?, talk);
    assert!(!case.stored(WORKER.action)?.exists());
    assert_eq!(found(&case.stored(READER.action)?)?, review);
    assert_eq!(found(&case.file())?, bell);
    let roster = case.folder.store().reading().roster()?;
    let known = roster.known_to(READER.session, READER.conversation);
    assert_eq!(known, [WORKER.action.parse()?]);
    Ok(())
}

/// Breaks: go on in a long conversation that the cache holds no more, which costs more than a new one; begin a new one while the
/// cache holds it, or where it is short or was shortened after its last call; lose the one that is left; or say in the log that a stored one began anew.
#[test]
fn a_long_conversation_past_its_cache_is_not_gone_on_with() -> Outcome {
    let short = u64::from(WORKER.tokens);
    let boundary = "{\"type\":\"system\",\"subtype\":\"compact_boundary\"}\n";
    for (over, back, after, goes_on) in [
        (short - 1, "2026-12-18T12:20:00Z", "", false),
        (short, "2026-12-18T12:20:00Z", "", true),
        (short - 1, "2026-12-17T12:20:00Z", "", true),
        (short - 1, "2026-12-18T12:20:00Z", boundary, true),
    ] {
        let mut case = Case::open()?;
        let lines = fs::read_to_string(case.file())?;
        fs::write(case.file(), lines.trim_end().to_owned() + "\n" + after)?;
        let rule = format!("[rest]\nover = {over}\ncached = \"12h\"\n");
        fs::write(case.build.path().join("fresh.toml"), rule)?;
        let talk = found(&case.file())?;
        case.next(BELL)?;
        case.pass(NOW)?;
        case.next(WORKER.action)?;
        assert_eq!(case.pass(back)?.len(), 1);
        assert_eq!(found(&case.file())? == talk, goes_on, "{over} {back}");
        let roster = case.folder.store().reading().roster()?;
        let began = roster.began(&WORKER.action.parse()?);
        let is_new = began == Some(At::from(back.parse::<Timestamp>()?));
        assert_eq!(is_new, !goes_on, "{over} {back}: {began:?}");
        let stored = case.stored(WORKER.action)?;
        let kept = fs::read_dir(stored.parent().ok_or("a folder")?)?;
        let mut kept = kept.collect::<Result<Vec<_>, _>>()?.into_iter();
        let is_kept = kept.any(|file| found(&file.path()).is_ok_and(|one| one == talk));
        assert_eq!(is_kept, !goes_on, "{over} {back}");
    }
    Ok(())
}

/// Breaks: go on with the exchange of a conversation that the chat runs no more, whose place under the old name nobody reads.
#[test]
fn a_chat_that_was_cleared_meanwhile_is_exchanged_as_it_is_now() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.set(|state| {
        state.keeps = Some(Kept::Other("a person typed in it a moment ago".to_owned()))
    });
    assert_eq!(case.pass(NOW)?, []);

    let cleared = "00000000-0000-4000-8000-00000000c1ea";
    let began = Change::Began(Began {
        at: "2026-12-17T12:10:30+00:00".parse()?,
        session: WORKER.session.to_owned(),
        conversation: cleared.to_owned(),
        empty: true,
    });
    let lines = [began.line()?];
    case.folder
        .store()
        .write(|write| write.add_lines("staff", &lines, "staff"))?;
    fs::write(
        case.file().with_file_name(format!("{cleared}.jsonl")),
        "new",
    )?;
    case.set(|state| (state.keeps, state.live) = (None, Some(cleared.to_owned())));
    assert_eq!(case.pass("2026-12-17T12:21:00Z")?.len(), 1);
    assert_eq!(found(&case.file())?, talk);
    let roster = case.folder.store().reading().roster()?;
    assert_eq!(roster.known_to(WORKER.session, cleared), [BELL.parse()?]);
    Ok(())
}

/// Breaks: take a chat's conversation away before it is known that a new one can begin; or let the settings' check pass a file that
/// no chat reads, or that would begin every conversation under the same name.
#[test]
fn a_beginning_that_no_chat_reads_leaves_the_chat_as_it_is() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    let begins = case.build.path().join("begins.jsonl");
    for (text, why) in [
        (None, "does not read"),
        (
            Some("{\"type\":\"user\"}\n"),
            "names the conversation nowhere",
        ),
        (Some("{\"a\":\"{conversation}\"}\n[]\n"), ":2 is no object"),
        (
            Some("{\"a\":\"{conversation} {cwd}\"}\n"),
            "does not name the chat's folder",
        ),
        (
            Some("{\"a\":\"{conversation}\",\"cwd\":\"/work\"}\n{\"cwd\":\"{cwd}\"}\n"),
            "does not name the chat's folder",
        ),
    ] {
        match text {
            Some(text) => fs::write(&begins, text)?,
            None => fs::remove_file(&begins)?,
        }
        let build = Build::at(case.build.path());
        let set = Exchanges::of(&build)?.ok_or("the settings")?;
        let refused = set.beginning(&build).err().ok_or("it is refused")?;
        assert!(refused.to_string().contains(why), "{refused}");
        case.told = Told::default();
        let tells = case.pass(NOW)?;
        assert!(tells[0].text.contains(why), "{tells:?}");
        assert!(tells[0].text.starts_with("The chat of dev-1 "), "{tells:?}");
        assert_eq!(found(&case.file())?, talk);
        assert!(case.chats.0.lock().expect("no panic").up);
        assert!(!case.is_under_way()?, "it did not begin");
    }
    fs::write(&begins, BEGINS)?;
    assert_eq!(case.pass(NOW)?[0].address, WORKER.session);
    assert!(!case.is_under_way()?, "it came there");
    Ok(())
}

/// Breaks: take the fault of an earlier row for known at a later one, or at the same one a day later.
#[test]
fn the_lead_hears_of_the_same_fault_at_a_later_row() -> Outcome {
    let mut case = Case::open()?;
    fs::remove_file(case.build.path().join("begins.jsonl"))?;
    case.next(BELL)?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    assert_eq!(case.pass(NOW)?, [], "the lead knows");
    case.set(|state| state.next.clear());
    assert_eq!(case.pass("2026-12-17T12:11:00Z")?, []);
    case.next(BELL)?;
    assert_eq!(case.pass("2026-12-18T12:11:00Z")?.len(), 1, "a day later");
    case.next("developer/work/T-0001/Fee")?;
    let tells = case.pass("2026-12-18T12:12:00Z")?;
    assert!(tells[0].text.contains("T-0001/Fee"), "{tells:?}");
    Ok(())
}

/// Breaks: end a chat in which a turn runs or a person typed; or exchange that of a member whom the settings do not name.
#[test]
fn a_chat_that_something_keeps_stays_as_it_is() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.set(|state| state.keeps = Some(Kept::Turn));
    assert_eq!(case.pass(NOW)?, []);
    assert!(case.duty.waits && case.chats.0.lock().expect("no panic").up);
    assert_eq!(found(&case.file())?, talk);

    let mut other = Case::open()?;
    let set = "for = [\"architect\"]\nbegins = \"begins.jsonl\"\n";
    fs::write(other.build.path().join("exchange.toml"), set)?;
    other.next(BELL)?;
    assert_eq!(other.pass(NOW)?, []);
    assert!(other.chats.0.lock().expect("no panic").up);
    Ok(())
}

/// Break: await the chat and look no more in this pass, and a record that was corrected just before rings nothing.
#[test]
fn a_chat_whose_record_is_corrected_before_it_is_awaited_goes_on_at_once() -> Outcome {
    let mut case = Case::open()?;
    case.next(BELL)?;
    case.set(|state| {
        state.live = Some(READER.conversation.to_owned());
        state.corrected = true;
    });
    let tells = case.pass(NOW)?;
    let told: Vec<&str> = tells.iter().map(|tell| &*tell.address).collect();
    assert_eq!(told, [WORKER.session]);
    Ok(())
}

/// The member takes its next row, and its process ends before the next pass; at first the process of another chat still runs the
/// conversation, and the lead hears of it once. Breaks: ask a process that is gone what it ran, and the member stands still until
/// somebody writes to it; tell the lead at each pass, or nobody; or go by the staff log alone, and the other chat loses what it
/// runs. Or go by the folder that a conversation of another member
/// names, and the chat works there.
#[test]
fn a_chat_whose_process_is_gone_goes_on_all_the_same() -> Outcome {
    let mut case = Case::open()?;
    let talk = format!(
        "{{\"cwd\":\"{FOLDER}\"}}\n{}",
        fs::read_to_string(case.file())?
    );
    fs::write(case.file(), &talk)?;
    case.next(BELL)?;
    case.set(|state| {
        state.up = false;
        state.others = vec![WORKER.conversation.to_owned()];
    });
    let tells = case.pass(NOW)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, TEAM_LEAD);
    assert!(
        tell.text.contains("no process of the chat runs"),
        "{tell:?}"
    );
    assert_eq!(case.pass("2026-12-17T12:11:00Z")?, [], "the lead knows");
    assert!(case.duty.waits, "it is tried again in a minute");
    assert_eq!(
        fs::read_to_string(case.file())?,
        talk,
        "another chat runs it"
    );
    case.set(|state| state.others.clear());
    let tells = case.pass("2026-12-17T12:21:00Z")?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, WORKER.session);
    let begun = fs::read_to_string(case.file())?;
    assert!(begun != talk && begun.contains(FOLDER), "{begun}");
    fs::write(case.file(), "{\"cwd\":\"/work/dev-2\"}\n")?;
    case.next(WORKER.action)?;
    case.pass("2026-12-17T12:32:00Z")?;
    assert_eq!(fs::read_to_string(case.file())?, talk);
    let roster = case.folder.store().reading().roster()?;
    let runs_in = roster.folders.get(WORKER.session).map(String::as_str);
    assert_eq!(runs_in, Some(FOLDER));
    Ok(())
}

/// Breaks: go by what a member wrote down alone, and it takes the conversation of another chat away while that runs.
#[test]
fn a_member_that_names_the_conversation_of_another_chat_moves_nothing() -> Outcome {
    let mut case = Case::open()?;
    let file = READER.transcript(&Home::at(case.home.path()));
    let review = found(&file)?;
    let began = Change::Began(Began {
        at: "2026-12-17T12:00:00+00:00".parse()?,
        session: WORKER.session.to_owned(),
        conversation: READER.conversation.to_owned(),
        empty: false,
    });
    let lines = [began.line()?];
    case.folder
        .store()
        .write(|write| write.add_lines("staff", &lines, "staff"))?;
    // A process that is gone names nothing: then the reader's own line tells.
    for (up, now) in [(true, NOW), (false, "2026-12-17T12:21:00Z")] {
        case.next(BELL)?;
        case.set(|state| state.up = up);
        let tells = case.pass(now)?;
        assert_eq!(
            found(&file)?,
            review,
            "the reader's chat lost its conversation: {tells:?}"
        );
    }
    Ok(())
}

/// Breaks: leave what the hooks know of a conversation behind as that steps aside, and the new one passes for having read it.
#[test]
fn a_new_conversation_past_the_cache_was_told_nothing() -> Outcome {
    let mut case = Case::open()?;
    let over = u64::from(WORKER.tokens) - 1;
    let rule = format!("[rest]\nover = {over}\ncached = \"12h\"\n");
    fs::write(case.build.path().join("fresh.toml"), rule)?;
    let seen = case.duty.home.cache("co/seen").join(WORKER.conversation);
    fs::write(&seen, "what it read")?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.pass(NOW)?;
    assert!(!seen.exists());
    case.next(WORKER.action)?;
    case.pass("2026-12-18T12:20:00Z")?;
    assert_ne!(found(&case.file())?, talk, "it is a new one");
    assert!(!seen.exists(), "the new one has what the old one read");
    Ok(())
}

/// Break: end the pass at a chat of which nobody can read what keeps it, and no other chat gets to its next piece.
#[test]
fn a_chat_that_does_not_read_holds_up_no_other() -> Outcome {
    let mut case = Case::open()?;
    case.next(BELL)?;
    let worker = case.chats.0.lock().expect("no panic").next.clone();
    case.next_of(&READER, "developer/work/T-0001/Fee")?;
    case.set(|state| {
        state.next.splice(0..0, worker);
        state.unread = Some(WORKER.session);
    });
    let told = |tells: Vec<Tell>| -> Vec<String> {
        tells.into_iter().map(|tell| tell.address).collect()
    };
    assert_eq!(told(case.pass(NOW)?), [TEAM_LEAD]);
    let now = NOW.parse()?;
    assert_eq!(case.duty.next(now), Some(now), "the other one is next");
    assert_eq!(told(case.pass(NOW)?), [READER.session]);
    Ok(())
}

/// Breaks: keep the row that an exchange was first for while something keeps the chat.
#[test]
fn a_chat_whose_next_row_changed_meanwhile_goes_to_that_one() -> Outcome {
    let mut case = Case::open()?;
    case.next(BELL)?;
    case.set(|state| {
        state.keeps = Some(Kept::Other("a person typed in it a moment ago".to_owned()))
    });
    assert_eq!(case.pass(NOW)?, []);
    case.next("developer/work/T-0001/Fee")?;
    case.set(|state| state.keeps = None);
    let tells = case.pass("2026-12-17T12:21:00Z")?;
    assert!(tells[0].text.contains("T-0001/Fee"), "{tells:?}");
    Ok(())
}

/// Breaks: end the chat before its next conversation has a free place, and it has none at all; go on in another one than that;
/// have it know the row still that the chat's own one is kept by, and the next take of that row stays here; or lose when it began.
#[test]
fn a_row_left_in_a_cleared_conversation_with_another_one() -> Outcome {
    let mut case = Case::open()?;
    let old = "00000000-0000-4000-8000-00000000c1ea";
    let began = |at: &str, conversation: &str| -> Outcome<String> {
        Ok(Change::Began(Began {
            at: at.parse()?,
            session: WORKER.session.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        })
        .line()?)
    };
    let holds = |at: &str, conversation: &str, actions: &[&str]| -> Outcome<String> {
        let actions: Result<Vec<Action>, _> =
            actions.iter().map(|one| one.parse()).collect();
        Ok(Change::Holds(Holds {
            at: at.parse()?,
            session: WORKER.session.to_owned(),
            conversation: conversation.to_owned(),
            actions: actions?,
            begun: false,
            given: Vec::new(),
        })
        .line()?)
    };
    let lines = [
        began("2026-12-17T10:40:00+00:00", old)?,
        holds("2026-12-17T10:41:00+00:00", old, &[WORKER.action, BELL])?,
        began("2026-12-17T10:50:00+00:00", WORKER.conversation)?,
        holds(
            "2026-12-17T10:51:00+00:00",
            WORKER.conversation,
            &[WORKER.action],
        )?,
    ];
    case.folder
        .store()
        .write(|write| write.add_lines("staff", &lines, "staff"))?;
    fs::write(case.file().with_file_name(format!("{old}.jsonl")), "old")?;
    case.next(BELL)?;
    let tells = case.pass(NOW)?;
    assert!(
        case.file().exists(),
        "the chat has no conversation: {tells:?}"
    );
    assert_eq!(tells[0].address, WORKER.session);
    assert_eq!(fs::read_to_string(case.file())?, "old");
    assert_eq!(case.knows()?, [BELL]);
    let roster = case.folder.store().reading().roster()?;
    let began = roster.began(&BELL.parse()?);
    assert_eq!(began, Some("2026-12-17T10:41:00+00:00".parse()?));
    Ok(())
}

/// The worker's conversation lost its first row, and another one that knows the row which is left began at another time. Break:
/// take the two for one, and what only that one was told counts as told here.
#[test]
fn a_conversation_that_lost_its_first_row_keeps_its_own_beginning() -> Outcome {
    let mut case = Case::open()?;
    case.folder.create("Shop", &session("local_manager"));
    let other = "00000000-0000-4000-8000-00000000c1ea";
    case.takes(&WORKER, "Menu")?;
    case.takes(&WORKER, "Bell")?;
    case.takes(&READER, "Menu")?;
    case.logs(&[
        holds_line(WORKER.session, WORKER.conversation, &[WORKER.action, BELL])?,
        holds_line(READER.session, other, &[BELL])?,
    ])?;
    let bell: Action = BELL.parse()?;
    let roster = case.folder.store().reading().roster()?;
    let own = roster.conversation_began(WORKER.conversation);
    assert_ne!(roster.began(&bell), own);
    case.next("developer/work/T-0001/Fee")?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    let roster = case.folder.store().reading().roster()?;
    assert_eq!(roster.content(&bell), (&[bell.clone()][..], false));
    assert_eq!(roster.began(&bell), own);
    Ok(())
}

/// Break: give a conversation whose beginning nobody knows that of another one, which the same action kept before.
#[test]
fn a_conversation_of_no_known_beginning_gets_none_of_another_one() -> Outcome {
    let mut case = Case::open()?;
    let old = "00000000-0000-4000-8000-00000000c1ea";
    let other = "00000000-0000-4000-8000-00000000be11";
    let laid = Change::Laid(Laid {
        at: "2026-12-17T11:01:00+00:00".parse()?,
        session: WORKER.session.to_owned(),
        folder: None,
        anew: false,
        began: None,
    });
    case.logs(&[
        holds_line(READER.session, other, &[BELL])?,
        runs_line("2026-12-17T11:00:00+00:00", old)?,
        holds_line(WORKER.session, old, &["developer/work/T-0001/Fee", BELL])?,
        laid.line()?,
        runs_line("2026-12-17T11:02:00+00:00", WORKER.conversation)?,
    ])?;
    fs::write(case.file().with_file_name(format!("{old}.jsonl")), "old")?;
    let bell: Action = BELL.parse()?;
    let roster = case.folder.store().reading().roster()?;
    assert_eq!(roster.conversation_began(old), None);
    assert!(roster.began(&bell).is_some());
    case.next(BELL)?;
    case.pass(NOW)?;
    assert_eq!(fs::read_to_string(case.file())?, "old");
    let roster = case.folder.store().reading().roster()?;
    assert_eq!(roster.began(&bell), None);
    Ok(())
}

/// A stop behind the first move, then a file that comes up in the chat before the staff log has its line. Break: take that for
/// the conversation of the row, and keep it by the row's key.
#[test]
fn a_file_that_came_up_before_the_log_leaves_the_stored_one() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.set(|state| state.stays = Some("it runs still".to_owned()));
    case.pass(NOW)?;
    let stored = case.stored(WORKER.action)?;
    fs::create_dir_all(stored.parent().ok_or("a folder")?)?;
    fs::rename(case.file(), &stored)?;
    fs::write(case.file(), "came up")?;
    case.set(|state| state.stays = None);
    let tells = case.pass("2026-12-17T12:15:00Z")?;
    assert_eq!(tells.len(), 1);
    assert_eq!(tells[0].address, TEAM_LEAD);
    assert_eq!(found(&stored)?, talk);
    assert_eq!(fs::read_to_string(case.file())?, "came up");
    fs::remove_file(case.file())?;
    case.pass("2026-12-17T12:16:00Z")?;
    assert_eq!(found(&stored)?, talk, "it goes on once the other is gone");
    assert_eq!(case.knows()?, [BELL]);
    Ok(())
}

/// Break: exchange a chat for a row that its member gave back while a person's words kept it.
#[test]
fn a_row_let_go_meanwhile_leaves_the_chat_as_it_is() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(BELL)?;
    case.set(|state| {
        state.keeps = Some(Kept::Other("a person typed in it a moment ago".to_owned()))
    });
    assert_eq!(case.pass(NOW)?, []);
    case.set(|state| (state.keeps, state.next) = (None, Vec::new()));
    let tells = case.pass("2026-12-17T12:21:00Z")?;
    assert_eq!(found(&case.file())?, talk, "{tells:?}");
    Ok(())
}

/// Break: let what the conversation read after its summary go with it, and nobody on the new row hears of it.
#[test]
fn the_message_that_starts_the_chat_names_what_was_read_last() -> Outcome {
    let mut case = Case::open()?;
    let read = format!("read {MESSAGE} at its end");
    case.next(BELL)?;
    let tells = case.pass(NOW)?;
    assert!(tells[0].text.contains(&read), "{tells:?}");
    case.pass("2026-12-17T12:11:00Z")?;
    case.next(BELL)?;
    let tells = case.pass("2026-12-17T12:21:00Z")?;
    assert!(
        !tells[0].text.contains(&read),
        "it goes on itself: {tells:?}"
    );
    Ok(())
}

/// The line of a member of `session` that `conversation` knows `actions`.
fn holds_line(session: &str, conversation: &str, actions: &[&str]) -> Outcome<String> {
    let actions: Result<Vec<Action>, _> = actions.iter().map(|one| one.parse()).collect();
    let holds = Change::Holds(Holds {
        at: "2026-12-17T11:00:00+00:00".parse()?,
        session: session.to_owned(),
        conversation: conversation.to_owned(),
        actions: actions?,
        begun: false,
        given: Vec::new(),
    });
    Ok(holds.line()?)
}

/// The line of the worker that its chat runs `conversation` since `at`.
fn runs_line(at: &str, conversation: &str) -> Outcome<String> {
    let began = Change::Began(Began {
        at: at.parse()?,
        session: WORKER.session.to_owned(),
        conversation: conversation.to_owned(),
        empty: false,
    });
    Ok(began.line()?)
}

impl Case {
    fn logs(&self, lines: &[String]) -> Outcome {
        let store = self.folder.store();
        store.write(|write| write.add_lines("staff", lines, "staff"))?;
        Ok(())
    }
}

/// A person's stop holds a chat that knows its next row, and one that nothing keeps is only told to go on. Breaks: write that a
/// conversation was laid there, by which the stop ends; not ask what keeps it; or tell it nothing after a stop of the daemon.
#[test]
fn a_chat_that_knows_its_next_row_keeps_a_persons_stop() -> Outcome {
    let mut case = Case::open()?;
    let line = holds_line(WORKER.session, WORKER.conversation, &[WORKER.action, BELL])?;
    case.logs(&[line])?;
    let talk = found(&case.file())?;
    let laid = |case: &Case| -> Outcome<bool> {
        let roster = case.folder.store().reading().roster()?;
        Ok(roster.laid.contains_key(WORKER.session))
    };
    case.next(BELL)?;
    case.set(|state| state.keeps = Some(Kept::Other("a person stopped it".to_owned())));
    assert_eq!(case.pass(NOW)?, []);
    assert!(case.duty.waits && !laid(&case)?);

    case.set(|state| state.keeps = None);
    let tells = case.pass("2026-12-17T12:15:00Z")?;
    assert_eq!(tells[0].address, WORKER.session);
    assert!(!laid(&case)?, "nothing was laid");
    assert_eq!(found(&case.file())?, talk);
    // The message is not known to be out.
    case.told = Told::default();
    assert_eq!(case.pass("2026-12-17T12:16:00Z")?, tells);
    assert_eq!(case.pass("2026-12-17T12:17:00Z")?, []);
    Ok(())
}

/// A member writes that the conversation of another chat knows its row. Breaks: take it for one that its own chat left, though
/// the log has another member run it, or a process does whose chat no line names.
#[test]
fn a_row_given_to_the_conversation_of_another_chat_leaves_it_there() -> Outcome {
    let given = holds_line(WORKER.session, READER.conversation, &[BELL])?;
    let known = holds_line(READER.session, READER.conversation, &[READER.action, BELL])?;
    let named = [
        known,
        runs_line("2026-12-17T11:10:00+00:00", READER.conversation)?,
        runs_line("2026-12-17T11:11:00+00:00", WORKER.conversation)?,
    ];
    for lines in [&[given][..], &named] {
        let mut case = Case::open()?;
        let file = READER.transcript(&Home::at(case.home.path()));
        let review = found(&file)?;
        case.logs(lines)?;
        case.next(BELL)?;
        let tells = case.pass(NOW)?;
        assert_eq!(tells[0].address, WORKER.session, "{lines:?}");
        assert_eq!(found(&file)?, review, "{lines:?}");
        assert_ne!(found(&case.file())?, review, "{lines:?}");
    }

    let mut case = Case::open()?;
    let person = "00000000-0000-4000-8000-00000000c1ea";
    let file = case.file().with_file_name(format!("{person}.jsonl"));
    fs::write(&file, "a person's")?;
    case.logs(&[holds_line(WORKER.session, person, &[BELL])?])?;
    case.next(BELL)?;
    case.set(|state| state.others = vec![person.to_owned()]);
    case.pass(NOW)?;
    assert_eq!(fs::read_to_string(&file)?, "a person's");
    assert_eq!(case.knows()?, [BELL]);
    Ok(())
}

impl Case {
    /// The member of `chat` takes `row` of the first task.
    fn takes(&self, chat: &Chat, row: &str) -> Outcome {
        self.takes_from(chat, row, (None, None))
    }

    /// The same, where the chat `leaves` a conversation for the row, or the row `joins` another one.
    fn takes_from(
        &self,
        chat: &Chat,
        row: &str,
        (leaves, joins): (Option<&str>, Option<&str>),
    ) -> Outcome {
        let taken = Taken {
            role: "developer".to_owned(),
            member: chat.session.to_owned(),
            name: chat.name.to_owned(),
            row: row.to_owned(),
            repos: Vec::new(),
            word: None,
            leaves: leaves.map(str::to_owned),
            said: TakeSaid {
                joins: joins.map(str::to_owned),
                ..TakeSaid::default()
            },
        };
        self.folder
            .append("T-0001", &session(chat.session), taken.into(), None)?;
        Ok(())
    }
}

/// The worker clears its conversation and works on in a new one, of which no line says what that knows. Breaks: store it by no
/// name as the chat goes to a review or to another row, and the row goes on in the one from before; or let what was written for
/// the next row keep the chat in the conversation that it leaves for that; or say that this one knows a row which was taken with
/// the next one.
#[test]
fn a_cleared_chat_comes_back_to_the_rows_that_it_worked_on() -> Outcome {
    const CLEARED: &str = "00000000-0000-4000-8000-00000000c1ea";
    for next in [READS, BELL] {
        let mut case = Case::open()?;
        case.folder.create("Shop", &session("local_manager"));
        let before = found(&case.file())?;
        case.logs(&[runs_line("2026-12-17T11:10:00+00:00", CLEARED)?])?;
        let file = case.file().with_file_name(format!("{CLEARED}.jsonl"));
        fs::write(&file, "since the clear")?;
        let talk = found(&file)?;
        case.set(|state| state.live = Some(CLEARED.to_owned()));
        case.takes(&WORKER, "Menu")?;
        let rows = ["Menu", "Bell", "Chime"].map(|row| {
            format!("| {row} | dev-1 (took; was free (developer)) | open |\n")
        });
        let plan = format!("| row | owner | state |\n|---|---|---|\n{}", rows.concat());
        fs::write(case.folder.root().join("T-0001/plan.md"), plan)?;
        case.takes_from(&WORKER, "Bell", (Some(CLEARED), None))?;
        case.takes_from(&WORKER, "Chime", (None, Some("Bell")))?;
        let later = LookLater {
            row: "Bell".to_owned(),
            requests: BTreeSet::new().into(),
            comes: "the chime".to_owned(),
        };
        case.folder
            .append("T-0001", &session(WORKER.session), later.into(), None)?;

        case.next(next)?;
        assert_eq!(case.pass(NOW)?.len(), 1, "{next}");
        assert_ne!(found(&file)?, talk, "{next}");
        assert_eq!(found(&case.stored(WORKER.action)?)?, talk, "{next}");
        let roster = case.folder.store().reading().roster()?;
        let kept = roster.content(&WORKER.action.parse()?);
        assert_eq!(kept, (&[WORKER.action.parse()?][..], false), "{next}");
        case.pass("2026-12-17T12:11:00Z")?;

        case.next(WORKER.action)?;
        assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1, "{next}");
        assert_eq!(found(&file)?, talk, "{next}");
        assert_eq!(found(&case.file())?, before, "{next}");
    }
    Ok(())
}

/// The worker goes from its row to a review, clears its chat there and goes to another row. Break: keep the cleared conversation
/// by the row that was only taken before it began, and the one in which the row was worked on is not found again, also where that
/// one began by a clear itself.
#[test]
fn a_chat_cleared_in_a_review_leaves_the_row_its_own_conversation() -> Outcome {
    const FIRST: &str = "00000000-0000-4000-8000-00000000c1ea";
    const SECOND: &str = "00000000-0000-4000-8000-00000000c1eb";
    for at_the_row in [false, true] {
        let mut case = Case::open()?;
        case.folder.clock().set("2026-12-17T12:05:00Z".parse()?);
        case.folder.create("Shop", &session("local_manager"));
        let clears = |case: &Case, at: &str, conversation: &str| -> Outcome<PathBuf> {
            let file = case.file().with_file_name(format!("{conversation}.jsonl"));
            fs::write(&file, conversation)?;
            case.logs(&[runs_line(at, conversation)?])?;
            case.set(|state| state.live = Some(conversation.to_owned()));
            Ok(file)
        };
        let worked_in = match at_the_row {
            true => clears(&case, "2026-12-17T12:04:00+00:00", FIRST)?,
            false => case.file(),
        };
        let talk = found(&worked_in)?;
        case.takes(&WORKER, "Menu")?;
        case.next(READS)?;
        assert_eq!(case.pass(NOW)?.len(), 1, "{at_the_row}");
        assert_eq!(found(&case.stored(WORKER.action)?)?, talk, "{at_the_row}");
        case.pass("2026-12-17T12:11:00Z")?;

        let cleared = clears(&case, "2026-12-17T12:15:00+00:00", SECOND)?;
        case.next(BELL)?;
        assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1, "{at_the_row}");
        assert_eq!(found(&case.stored(WORKER.action)?)?, talk, "{at_the_row}");
        case.pass("2026-12-17T12:21:00Z")?;

        case.next(WORKER.action)?;
        assert_eq!(case.pass("2026-12-17T12:30:00Z")?.len(), 1, "{at_the_row}");
        assert_eq!(found(&cleared)?, talk, "{at_the_row}");
    }
    Ok(())
}

/// The reader's conversation says first that it knows a row which the worker took last: it had it before, or its member only
/// wrote that down. Break: keep it by that row as it goes to another one, and the worker goes on in it; or lose its other rows.
#[test]
fn a_row_goes_on_in_the_conversation_of_who_took_it_last() -> Outcome {
    const FEE: &str = "developer/work/T-0001/Fee";
    const ROOF: &str = "developer/work/T-0001/Roof";
    for own in [&[][..], &[FEE, ROOF]] {
        let mut case = Case::open()?;
        case.folder.create("Shop", &session("local_manager"));
        let talk = found(&case.file())?;
        let reads = READER.transcript(&Home::at(case.home.path()));
        let review = found(&reads)?;
        case.takes(&READER, "Menu")?;
        case.takes(&WORKER, "Menu")?;
        case.takes(&READER, "Fee")?;
        case.takes(&READER, "Roof")?;
        let known = [&[WORKER.action], own].concat();
        case.logs(&[
            holds_line(READER.session, READER.conversation, &known)?,
            holds_line(WORKER.session, WORKER.conversation, &[WORKER.action])?,
        ])?;
        case.next(BELL)?;
        assert_eq!(case.pass(NOW)?.len(), 1);
        case.pass("2026-12-17T12:11:00Z")?;
        case.next_of(&READER, "developer/work/T-0001/Shelf")?;
        assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1);
        case.pass("2026-12-17T12:21:00Z")?;

        case.next(WORKER.action)?;
        assert_eq!(case.pass("2026-12-17T12:30:00Z")?.len(), 1);
        case.pass("2026-12-17T12:31:00Z")?;
        assert_eq!(found(&case.file())?, talk, "{own:?}");
        if !own.is_empty() {
            case.next_of(&READER, ROOF)?;
            assert_eq!(case.pass("2026-12-17T12:40:00Z")?.len(), 1);
            assert_eq!(found(&reads)?, review, "it knows its second row");
        }
    }
    Ok(())
}

/// A member writes that a conversation knows its row which no process runs and no line names: a person's closed chat, in the
/// folder of another project. Breaks: take it by the line alone, for the chat of who wrote it or for another member's; or
/// leave one that the other member's chat left in its own folder.
#[test]
fn a_closed_chat_of_another_folder_keeps_its_conversation() -> Outcome {
    let old = "00000000-0000-4000-8000-00000000c1ea";
    for (named, is_theirs, comes) in [
        (WORKER, false, false),
        (READER, false, false),
        (READER, true, true),
    ] {
        let mut case = Case::open()?;
        let chats = case.duty.home.claude_projects();
        let folder = match is_theirs {
            true => case.file().parent().ok_or("a folder")?.to_owned(),
            false => chats.join("-person"),
        };
        fs::create_dir_all(&folder)?;
        let file = folder.join(format!("{old}.jsonl"));
        fs::write(&file, "its own")?;
        case.logs(&[holds_line(named.session, old, &[BELL])?])?;
        case.next(BELL)?;
        let tells = case.pass(NOW)?;
        let which = (named.name, is_theirs);
        assert_eq!(tells[0].address, WORKER.session, "{which:?}: {tells:?}");
        assert_eq!(file.exists(), !comes, "{which:?}");
        let has = fs::read_to_string(case.file())?;
        assert_eq!(has == "its own", comes, "{which:?}: {has}");
        assert_eq!(case.knows()?, [BELL]);
    }
    Ok(())
}

/// An older one lies in the place of the row, and the log does not know it any more. Break: move the one that the log knows to
/// where that lies, and each pass is refused while the chat has no process.
#[test]
fn an_older_stored_one_makes_room_for_the_next() -> Outcome {
    let mut case = Case::open()?;
    case.logs(&[holds_line(READER.session, "c-x", &[WORKER.action, BELL])?])?;
    let (alone, both) = (case.stored(BELL)?, case.stored(WORKER.action)?);
    let talk = found(&case.file())?;
    fs::create_dir_all(alone.parent().ok_or("a folder")?)?;
    for (file, text, at) in [(&alone, "alone", 1), (&both, "both", 2)] {
        fs::write(file, text)?;
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(at);
        fs::File::open(file)?.set_modified(at)?;
    }
    case.next(BELL)?;
    let tells = case.pass(NOW)?;
    assert_eq!(tells[0].address, WORKER.session, "{tells:?}");
    assert_eq!(fs::read_to_string(case.file())?, "both");
    assert_eq!(found(&both)?, talk);
    let kept = fs::read_dir(alone.parent().ok_or("a folder")?)?;
    let kept = kept.collect::<Result<Vec<_>, _>>()?;
    let texts = kept
        .iter()
        .filter_map(|file| fs::read_to_string(file.path()).ok());
    assert!(texts.into_iter().any(|text| text == "alone"), "it is kept");
    Ok(())
}

/// Two members of one role reviewed the same request beside their rows. Breaks: keep both conversations by that review, and the
/// second one takes the place of the first, whose member finds its own row no more.
#[test]
fn two_that_reviewed_one_request_each_keep_the_conversation_of_their_row() -> Outcome {
    const ROOF: &str = "developer/work/T-0001/Roof";
    let mut case = Case::open()?;
    case.folder.create("Shop", &session("local_manager"));
    let talk = found(&case.file())?;
    case.takes(&WORKER, "Menu")?;
    case.takes(&READER, "Roof")?;
    case.logs(&[
        holds_line(
            WORKER.session,
            WORKER.conversation,
            &[WORKER.action, READER.action],
        )?,
        holds_line(READER.session, READER.conversation, &[ROOF, READER.action])?,
    ])?;
    case.next(BELL)?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    case.pass("2026-12-17T12:11:00Z")?;
    case.next_of(&READER, "developer/work/T-0001/Shelf")?;
    assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1);
    case.pass("2026-12-17T12:21:00Z")?;
    case.next(WORKER.action)?;
    assert_eq!(case.pass("2026-12-17T12:30:00Z")?.len(), 1);
    assert!(
        found(&case.file())? == talk,
        "the worker lost its own row's conversation"
    );
    Ok(())
}

/// The worker takes its row again in the conversation of a review, while the row's own one is stored. Breaks: keep that of the review
/// by the row, and it takes the place of the row's own; or go on in the one that was laid there last.
#[test]
fn a_row_goes_on_in_the_conversation_that_was_begun_for_it() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.next(READER.action)?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    case.pass("2026-12-17T12:11:00Z")?;
    let review = found(&case.file())?;
    case.logs(&[holds_line(
        WORKER.session,
        WORKER.conversation,
        &[READER.action, WORKER.action],
    )?])?;
    case.next(BELL)?;
    assert_eq!(case.pass("2026-12-17T12:20:00Z")?.len(), 1);
    case.pass("2026-12-17T12:21:00Z")?;
    assert!(found(&case.stored(READER.action)?)? == review);
    // Whichever was laid there last.
    fs::File::options()
        .write(true)
        .open(case.stored(READER.action)?)?
        .set_modified(SystemTime::now() + Duration::from_secs(60))?;
    case.next(WORKER.action)?;
    assert_eq!(case.pass("2026-12-17T12:30:00Z")?.len(), 1);
    assert!(found(&case.file())? == talk, "it lost its own conversation");
    Ok(())
}

/// The worker's earlier conversation knows its row and a review, and the one that it runs the row alone. Break: keep the earlier
/// one by the row still as it goes on with the review, and it lies where that of the row goes.
#[test]
fn a_review_goes_on_beside_the_row_that_both_conversations_know() -> Outcome {
    const EARLIER: &str = "7d0c1f9e-5b2a-4c3d-8e4f-0000000000e1";
    let mut case = Case::open()?;
    let talk = fs::read_to_string(case.file())?;
    fs::write(
        case.file().with_file_name(format!("{EARLIER}.jsonl")),
        "the review",
    )?;
    case.logs(&[
        holds_line(WORKER.session, EARLIER, &[WORKER.action, READER.action])?,
        holds_line(WORKER.session, WORKER.conversation, &[WORKER.action])?,
    ])?;
    case.next(READER.action)?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    assert_eq!(fs::read_to_string(case.file())?, "the review");
    case.pass("2026-12-17T12:11:00Z")?;
    case.next(WORKER.action)?;
    assert_eq!(case.pass("2026-12-17T12:21:00Z")?.len(), 1);
    assert_eq!(fs::read_to_string(case.file())?, talk);
    assert_eq!(
        fs::read_to_string(case.stored(READER.action)?)?,
        "the review"
    );
    Ok(())
}

/// The worker reviewed apart from the work, and its chat left that conversation for an empty one. Break: forget that the daemon
/// began it for the review alone, and the author's next take begins the review anew.
#[test]
fn a_review_apart_that_a_chat_left_is_one_still() -> Outcome {
    const EARLIER: &str = "7d0c1f9e-5b2a-4c3d-8e4f-0000000000e2";
    let mut case = Case::open()?;
    fs::write(
        case.file().with_file_name(format!("{EARLIER}.jsonl")),
        "the review",
    )?;
    let begun = Change::Holds(Holds {
        at: "2026-12-17T11:00:00+00:00".parse()?,
        session: WORKER.session.to_owned(),
        conversation: EARLIER.to_owned(),
        actions: vec![READER.action()],
        begun: true,
        given: Vec::new(),
    });
    case.logs(&[begun.line()?])?;
    case.next(READER.action)?;
    case.set(|state| {
        state
            .next
            .iter_mut()
            .for_each(|next| next.room = Room::Apart)
    });
    assert_eq!(case.pass(NOW)?.len(), 1);
    assert_eq!(fs::read_to_string(case.file())?, "the review");
    let roster = case.folder.store().reading().roster()?;
    assert_eq!(roster.begun_for(WORKER.session), Some(&READER.action()));
    Ok(())
}

/// The line that the chat knows the review of [`READER`] alone in `conversation` since `at`.
fn reviews_line(
    at: &str,
    chat: &Chat,
    conversation: &str,
    begun: bool,
) -> Outcome<String> {
    let holds = Change::Holds(Holds {
        at: at.parse()?,
        session: chat.session.to_owned(),
        conversation: conversation.to_owned(),
        actions: vec![READER.action()],
        begun,
        given: vec![READER.action()],
    });
    Ok(holds.line()?)
}

/// Two members wrote parts of the request. The daemon began a conversation for the review of one of them; the other one's earlier
/// conversation says that it knows the review, by its member's own line. Break: take the word on the first for the second, whether
/// its chat left that one or runs it still.
#[test]
fn a_review_apart_of_another_author_vouches_for_no_other_conversation() -> Outcome {
    const EARLIER: &str = "7d0c1f9e-5b2a-4c3d-8e4f-0000000000e2";
    let own = [EARLIER, WORKER.conversation];
    for conversation in own {
        let mut case = Case::open()?;
        fs::write(
            case.file().with_file_name(format!("{conversation}.jsonl")),
            "the work and the review",
        )?;
        let (first, then) = ("2026-12-17T11:00:00+00:00", "2026-12-17T11:10:00+00:00");
        case.logs(&[
            reviews_line(first, &WORKER, conversation, false)?,
            reviews_line(then, &READER, READER.conversation, true)?,
        ])?;
        case.next(READER.action)?;
        case.set(|state| {
            state
                .next
                .iter_mut()
                .for_each(|next| next.room = Room::Apart)
        });
        assert_eq!(case.pass(NOW)?.len(), 1);
        assert_ne!(
            fs::read_to_string(case.file())?,
            "the work and the review",
            "{conversation}"
        );
        let roster = case.folder.store().reading().roster()?;
        assert_eq!(roster.begun_for(WORKER.session), Some(&READER.action()));
        let stored = case.stored(READER.action)?;
        assert!(!stored.exists(), "{conversation}");
        let is_kept = |path: PathBuf| {
            fs::read_to_string(path).is_ok_and(|talk| talk == "the work and the review")
        };
        let beside =
            [&*stored, &*case.file()].map(|path| path.parent().map(fs::read_dir));
        let mut beside = beside.into_iter().flatten().flatten().flatten().flatten();
        assert!(beside.any(|file| is_kept(file.path())), "{conversation}");
    }
    Ok(())
}

/// The worker's conversation that knows the review goes into the store while the daemon's one for another author runs. Break: go
/// by the line of the other one, or by its next take, and the worker reviews its own work in the stored one.
#[test]
fn a_review_apart_vouches_for_none_that_the_store_has() -> Outcome {
    let mut case = Case::open()?;
    let talk = fs::read_to_string(case.file())?;
    let (first, then) = ("2026-12-17T11:00:00+00:00", "2026-12-17T11:10:00+00:00");
    case.logs(&[
        reviews_line(first, &WORKER, WORKER.conversation, false)?,
        reviews_line(then, &READER, READER.conversation, true)?,
    ])?;
    case.next(BELL)?;
    assert_eq!(case.pass(NOW)?.len(), 1);
    assert_eq!(fs::read_to_string(case.stored(READER.action)?)?, talk);
    assert_eq!(case.pass("2026-12-17T12:11:00Z")?, []);
    let again = "2026-12-17T12:12:00+00:00";
    case.logs(&[reviews_line(again, &READER, READER.conversation, false)?])?;
    case.next(READER.action)?;
    case.set(|state| {
        state
            .next
            .iter_mut()
            .for_each(|next| next.room = Room::Apart)
    });
    assert_eq!(case.pass("2026-12-17T12:21:00Z")?.len(), 1);
    assert_ne!(fs::read_to_string(case.file())?, talk);
    Ok(())
}
