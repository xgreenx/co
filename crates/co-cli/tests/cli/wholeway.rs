//! The whole way of a piece of work between conversations, over the daemon's own look at the chats, their processes and their
//! files. No model, request or code stands behind it.

mod asked;
mod coworker;
mod handed_on;
mod lent;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    mem,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
    },
    slice,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
};

use co_cli::cmd::{
    daemon::exchanging::LiveChats,
    hook::{
        NOTED,
        lines::Lines,
    },
};
use co_core::{
    At,
    Body,
    Build,
    Clock as _,
    Decision,
    Home,
    HookRoom,
    PrRow,
    Refusal,
    Taken,
    Verdict,
    VerdictAct,
    WentBack,
    daemon::StoreId,
};
use co_fixtures::tasks::{
    URL,
    pull,
    session,
    takes,
    verdict_of,
};
use co_messages::{
    envelope::Received,
    members::Staff as _,
    messages::record::{
        MessageId,
        Record,
        Sent,
    },
    msg::{
        runs::{
            Runs,
            Sitting,
        },
        shown::{
            Shown,
            TooLongFor,
        },
    },
};
use co_store::{
    action::Action,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    settings::Settings,
};
use co_watch::{
    conversations::{
        Conversations,
        LiesAt,
        exchange::{
            Came,
            Chats,
            Exchange,
            Kept,
            LaidCalls,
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

use crate::exchanged::{
    BEGAN,
    Case,
    DEV,
    Outcome,
    RUNS,
};

/// A member of the author's role with nothing to do.
const PEER: &str = "local_peer";
/// The conversation that its processes run.
const PEER_RUNS: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000003";
/// What stands in conversations other than that of the review.
const NO_REVIEW: [&str; 2] = ["the work", "the peer's own"];
/// One more of that role, and the conversation that its processes run.
const THIRD: &str = "local_third";
const THIRD_RUNS: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000004";
/// The row of the author.
const ROW: &str = "Page";
/// The cache of a conversation ends an hour after its last call, and it is summed up in the last ten minutes of it.
const REST: &str = "[rest]\nover = 1000\ncached = \"1h\"\nsummed_before = \"10m\"\n";
/// More passes than any move has steps.
const PASSES: usize = 200;

/// The moment `time` of the day of the test.
fn at(time: &str) -> Outcome<At> {
    Ok(format!("2026-02-02T{time}:00+00:00").parse()?)
}

/// The conversation that the processes of `member` run.
fn runs_of(member: &str) -> &'static str {
    match member {
        DEV => RUNS,
        THIRD => THIRD_RUNS,
        _ => PEER_RUNS,
    }
}

/// Where the daemon stops.
#[derive(Default)]
struct Stop {
    /// How many more asks of the chats are answered; none where it does not stop.
    left: Option<usize>,
    /// Whether it stopped.
    stopped: bool,
    /// What leaves a chat once the process of that ended, and where each goes: what the hooks know of the conversation, then
    /// that itself. The staff log does not say so.
    away: Vec<(PathBuf, PathBuf)>,
}

/// The daemon's chats, up to the ask at which the daemon stops.
struct Stops {
    chats: LiveChats,
    stop: Mutex<Stop>,
}

impl Stops {
    fn stop(&self) -> MutexGuard<'_, Stop> {
        self.stop.lock().expect("no panic")
    }

    /// The chats, for one more ask.
    fn asked(&self) -> Result<&LiveChats, Refusal> {
        let mut stop = self.stop();
        match stop.left {
            Some(0) => {
                stop.stopped = true;
                Err(Refusal::new("the daemon stopped"))
            }
            left => {
                stop.left = left.map(|left| left - 1);
                Ok(&self.chats)
            }
        }
    }
}

impl Chats for Stops {
    fn next(
        &self,
        going: &BTreeMap<String, Action>,
        begins: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        self.asked()?.next(going, begins)
    }

    fn keeps(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        self.asked()?.keeps(session)
    }

    fn awaits(&self, session: &str) -> Result<(), Refusal> {
        self.asked()?.awaits(session)
    }

    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.asked()?.conversation(session)
    }

    fn folder(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.asked()?.folder(session)
    }

    fn is_live(&self, conversation: &str) -> Result<bool, Refusal> {
        self.asked()?.is_live(conversation)
    }

    fn free(&self, roster: &Roster) -> Result<BTreeSet<String>, Refusal> {
        self.asked()?.free(roster)
    }

    fn read_since(&self, session: &str, at: At) -> Result<Vec<MessageId>, Refusal> {
        self.asked()?.read_since(session, at)
    }

    fn messages(&self, ids: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        self.asked()?.messages(ids)
    }

    fn runs(&self, session: &str) -> Result<bool, Refusal> {
        self.asked()?.runs(session)
    }

    fn end(&self, session: &str) -> Result<(), Refusal> {
        let chats = self.asked()?;
        let ran = chats.runs(session)?;
        chats.end(session)?;
        let mut stop = self.stop();
        if stop.left.is_none() {
            return Ok(());
        }
        // Behind the end of the process first; the next time, behind the move that follows it.
        if !ran {
            if stop.away.is_empty() {
                return Ok(());
            }
            for (from, to) in mem::take(&mut stop.away) {
                fs::rename(from, to).map_err(Refusal::of)?;
            }
        }
        stop.stopped = true;
        Err(Refusal::new("the daemon stopped"))
    }
}

/// Each member takes its review itself.
pub(crate) struct Unopened;

impl Opens for Unopened {
    fn opens(&self, _: Came<'_>) -> Result<Opened, Refusal> {
        Ok(Opened::default())
    }

    fn lands(&self, _: Came<'_>, _: &LaidCalls) -> Result<(), Refusal> {
        Ok(())
    }
}

/// The process of a chat, which ends with the test.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// No review is called for.
struct NoSeats;

impl Sitting for NoSeats {
    fn open(&self) -> Option<Vec<Action>> {
        Some(Vec::new())
    }
}

impl Case {
    /// A developer `name` works in the chat `member`, whose conversation knows nothing.
    fn hires(&self, member: &str, name: &str) -> Outcome {
        let conversation = runs_of(member);
        self.logs(Change::Hired {
            at: BEGAN.parse()?,
            session: member.to_owned(),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        })?;
        self.logs(Change::Began(Began {
            at: BEGAN.parse()?,
            session: member.to_owned(),
            conversation: conversation.to_owned(),
            empty: true,
        }))?;
        self.logs(Change::Holds(Holds {
            at: BEGAN.parse()?,
            session: member.to_owned(),
            conversation: conversation.to_owned(),
            actions: Vec::new(),
            begun: false,
            given: Vec::new(),
        }))
    }
}

/// The author and a peer, each with a chat whose process runs a conversation.
struct Way {
    case: Case,
    duty: Exchange<Stops>,
    told: Told,
    /// Whether the daemon stops behind each step.
    stops: bool,
    processes: Vec<Process>,
}

impl Way {
    fn open(stops: bool) -> Outcome<Way> {
        let case = Case::open()?;
        let build = Build::at(case.folder.suite().root().join("settings"));
        let rest = build.path().join("fresh.toml");
        // A write through a link would change the sample of all tests.
        fs::remove_file(&rest)?;
        fs::write(rest, REST)?;
        let plan = format!(
            "| row | owner | state |\n|---|---|---|\n\
             | **{ROW}. one** | dry-developer (took; was free (developer)) | open |\n"
        );
        fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
        case.runs()?;
        case.hires(PEER, "dry-peer")?;
        let home = Home::at(case.home.path());
        let chats = case.chats();
        let duty = Exchange {
            store: Arc::clone(case.folder.shared()),
            id: StoreId::of(case.folder.root())?,
            home,
            build,
            chats: Stops {
                chats,
                stop: Mutex::default(),
            },
            opens: Box::new(Unopened),
            noted: NOTED.to_vec(),
            rung: Bell::hung().1,
            waits: false,
            looks_at: None,
        };
        let mut way = Way {
            case,
            duty,
            told: Told::default(),
            stops,
            processes: Vec::new(),
        };
        way.reads(&[])?;
        for (member, words) in [(DEV, "the work"), (PEER, "the peer's own")] {
            way.begins(member, words)?;
        }
        Ok(way)
    }

    /// The conversation of `member` begins with a turn of `words`.
    fn begins(&mut self, member: &str, words: &str) -> Outcome {
        let file = self.file(member);
        fs::create_dir_all(file.parent().ok_or("a folder")?)?;
        fs::write(file, "")?;
        self.turn(member, "09:00", words)
    }

    /// Where the chat of `member` reads its conversation.
    fn file(&self, member: &str) -> PathBuf {
        let projects = self.duty.home.claude_projects();
        projects
            .join("-dev")
            .join(format!("{}.jsonl", runs_of(member)))
    }

    fn stored(&self, action: &Action) -> Outcome<PathBuf> {
        let Exchange {
            home, id, build, ..
        } = &self.duty;
        Ok(Conversations::of(home, id, build)?.stored(action))
    }

    /// Where a page finds the conversation of `action`, which never holds one of the `others`, words of another one; none while
    /// it is to ask again.
    fn lies(&self, action: &Action, others: &[&str]) -> Outcome<Option<LiesAt>> {
        let Exchange {
            home, id, build, ..
        } = &self.duty;
        let conversations = Conversations::of(home, id, build)?;
        let roster = self.case.roster()?;
        let lies = match conversations.alone(&roster, slice::from_ref(action)) {
            Ok(lies) => lies,
            Err(why) if why.to_string().contains("ask again") => return Ok(None),
            Err(why) => return Err(why.into()),
        };
        if let LiesAt::Here(here) = &lies {
            let text = fs::read_to_string(&here.file)?;
            for words in others {
                assert!(!text.contains(words), "{action} shows {words:?}: {here:?}");
            }
        }
        Ok(Some(lies))
    }

    /// The same of a conversation that lies somewhere: whether a chat runs it.
    fn runs_in_chat(&self, action: &Action, others: &[&str]) -> Outcome<bool> {
        match self.lies(action, others)? {
            Some(LiesAt::Here(here)) => Ok(here.runs.is_some()),
            other => Err(format!("{action}: {other:?}").into()),
        }
    }

    /// The chat of `member` starts where no process of it runs, and a turn with `words` at `time` runs there and ends.
    fn turn(&mut self, member: &str, time: &str, words: &str) -> Outcome {
        if !self.duty.chats.chats.processes.runs(member)? {
            self.starts(member)?;
        }
        let mut file = OpenOptions::new().append(true).open(self.file(member))?;
        let at = at(time)?;
        let words = serde_json::to_string(words)?;
        writeln!(
            file,
            r#"{{"type":"user","uuid":"p-{time}","timestamp":"{at}","origin":{{"kind":"plugin"}},"message":{{"content":"Go on."}}}}"#
        )?;
        writeln!(
            file,
            r#"{{"type":"assistant","uuid":"a-{time}","timestamp":"{at}","message":{{"content":[{{"type":"text","text":{words}}}],"usage":{{"input_tokens":70000}}}}}}"#
        )?;
        Ok(())
    }

    fn starts(&mut self, member: &str) -> Outcome {
        let process = Process(Command::new("sleep").arg("600").spawn()?);
        let pid = process.0.id();
        self.processes.push(process);
        self.case.records(pid, (member, runs_of(member)), "idle")
    }

    /// The reviews that the author has, of its own request, each since a time.
    fn reads(&self, since: &[&str]) -> Outcome {
        let since: Vec<At> = since.iter().map(|time| at(time)).collect::<Outcome<_>>()?;
        self.case.has_seats(DEV, &since)
    }

    /// The author writes `body` into the task's log at `time`.
    fn writes(&self, time: &str, body: impl Into<Body>) -> Outcome {
        self.writes_as(DEV, time, body)
    }

    /// The same by `member`.
    fn writes_as(&self, member: &str, time: &str, body: impl Into<Body>) -> Outcome {
        let folder = &self.case.folder;
        folder.clock().set(at(time)?.into());
        folder.append(&self.case.task, &session(member), body.into(), None)?;
        Ok(())
    }

    /// The peer writes to the author at `time`.
    fn message(&self, time: &str) -> Outcome {
        let sent = self.written(time, "The page needs a title.")?;
        self.case.room.add(vec![Record::Sent(sent)])?;
        Ok(())
    }

    /// The peer writes `text` to whoever works on `action`.
    fn message_at(&self, time: &str, action: &Action, text: &str) -> Outcome {
        let sent = self.written(time, text)?.at_piece(action);
        self.case.room.add(vec![Record::Sent(sent)])?;
        Ok(())
    }

    /// What the author's chat has not read of what is its to read now.
    fn unread(&self) -> Outcome<Vec<String>> {
        self.unread_by(DEV)
    }

    /// The same of the chat of `member`.
    fn unread_by(&self, member: &str) -> Outcome<Vec<String>> {
        let build = Build::at(self.case.folder.suite().root().join("settings"));
        let runs = Runs {
            room: Arc::clone(&self.case.room),
            staff: Arc::clone(&self.case.staff),
            seats: Arc::new(NoSeats),
            settings: Settings::of(&build)?,
            turn: Arc::default(),
        };
        runs.tell()?;
        Ok(self.case.room.read(|mailroom| {
            let unread = mailroom.inbox(member).unread();
            unread.map(|sent| sent.text.clone()).collect()
        }))
    }

    /// A message of the peer to the author, with `text`.
    fn written(&self, time: &str, text: &str) -> Outcome<Sent> {
        let id = self.case.room.read(|mailroom| mailroom.next_id());
        Ok(Sent {
            id,
            at: at(time)?,
            sender: PEER.to_owned(),
            name: "dry-peer".to_owned(),
            to: vec![DEV.to_owned()],
            address: "dry-developer".to_owned(),
            text: text.to_owned(),
            files: Vec::new(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            acts: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        })
    }

    /// What a hook of the author's chat brings of the unread messages, which count as read then, and the same messages for a
    /// conversation that had none before and for one that had some.
    fn hears(&self) -> Outcome<[String; 3]> {
        self.hears_as(DEV)
    }

    /// The same of the chat of `member`.
    fn hears_as(&self, member: &str) -> Outcome<[String; 3]> {
        let room = &self.case.room;
        let unread: Vec<Sent> =
            room.read(|mailroom| mailroom.inbox(member).unread().cloned().collect());
        let directory = self.case.staff.reach()?.directory;
        let mut messages = Vec::new();
        for sent in &unread {
            messages.push(Received::of(sent, &directory)?);
        }
        let hook = HookRoom::hook();
        let (shown, 0) = Shown::fitting(messages, hook, hook, TooLongFor::Now) else {
            return Err("a message did not fit".into());
        };
        let brought =
            Lines::of(&self.duty.home).messages(&runs_of(member).parse()?, &shown);
        let ids: Vec<MessageId> = shown.ids().collect();
        room.mark_read(member, &ids, self.case.folder.clock().now().into())?;
        Ok([brought, shown.to_string(), shown.again()])
    }

    /// What the conversation in the author's chat knows by the staff log.
    fn knows(&self) -> Outcome<Vec<Action>> {
        Ok(self.case.roster()?.known_to(DEV, RUNS).to_vec())
    }

    /// Where each conversation lies, the staff log, and whose process runs: what a step of a move changes.
    fn stands(&self) -> Outcome<(BTreeMap<PathBuf, String>, String, [bool; 2])> {
        let processes = &self.duty.chats.chats.processes;
        let runs = [processes.runs(DEV)?, processes.runs(PEER)?];
        let mut files = BTreeMap::new();
        let mut folders = vec![self.case.home.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                match path.extension().and_then(|ends| ends.to_str()) {
                    _ if path.is_dir() => folders.push(path),
                    Some("jsonl" | "json") => {
                        files.insert(path.clone(), fs::read_to_string(&path)?);
                    }
                    _ => {}
                }
            }
        }
        Ok((files, self.case.folder.store().read_log("staff")?, runs))
    }

    /// How many conversations hold `words`.
    fn holding(&self, words: &str) -> Outcome<usize> {
        let (files, ..) = self.stands()?;
        Ok(files.values().filter(|text| text.contains(words)).count())
    }

    /// The daemon takes what is under way to its end at `time`, and what it tells the members. Where it stops, it does so at each
    /// ask of the chats, behind the end of each process, before it knows that its messages are out, and once the conversation in
    /// the first path of `away` lies in the second, before the staff log says so.
    fn goes(&mut self, time: &str, away: Option<(&Path, &Path)>) -> Outcome<Vec<Tell>> {
        let now = at(time)?.into();
        if let Some((file, stored)) = away.filter(|_| self.stops) {
            fs::create_dir_all(stored.parent().ok_or("a folder")?)?;
            let noted = self.duty.noted.iter().map(|folder| {
                let here = self.duty.home.cache(folder).join(RUNS);
                (here, stored.with_extension(folder.replace('/', "-")))
            });
            let mut away: Vec<_> = noted.filter(|(here, _)| here.exists()).collect();
            away.push((file.to_owned(), stored.to_owned()));
            self.duty.chats.stop().away = away;
        }
        let (mut asks, mut seen) = (0, BTreeSet::from([self.stands()?]));
        for _ in 0..PASSES {
            let mut stop = self.duty.chats.stop();
            (stop.left, stop.stopped) = (self.stops.then_some(asks), false);
            drop(stop);
            let mut told = self.told.clone();
            let passed = self.duty.pass(&mut told, now);
            let mut stop = self.duty.chats.stop();
            stop.left = None;
            let (stopped, is_away) = (stop.stopped, stop.away.is_empty());
            drop(stop);
            if stopped {
                self.lies(&Action::review("developer", pull(URL).into()), &NO_REVIEW)?;
                // From each new state on, it stops at the first ask again.
                asks = if seen.insert(self.stands()?) {
                    0
                } else {
                    asks + 1
                };
                continue;
            }
            let tells = passed?;
            assert!(is_away, "no process ended");
            if self.stops {
                let mut again = self.told.clone();
                assert_eq!(self.duty.pass(&mut again, now)?, tells);
            }
            self.told = told;
            assert_eq!(self.duty.pass(&mut self.told, now)?, []);
            return Ok(tells);
        }
        Err("the move comes to no end".into())
    }
}

/// The author hands its row in, reviews its own request, and goes back to the row, where a hook brings it the message that came
/// meanwhile. The review's conversation is summed up in the peer's chat before its cache ends. Breaks: review over the memory
/// of the work; go back to an empty conversation; leave what the hooks know of a conversation in the chat that it left; let the
/// author's chat, or none, sum the review up; keep it in the peer's chat; or lose or double a conversation where the daemon
/// stops on the way. Nor does a page find another conversation in the place of the review's at any step. Breaks: look for it by
/// the staff log without the files of what is under way; or read a lent one in the chat that has it.
#[test]
fn a_piece_goes_its_whole_way_also_where_the_daemon_stops() -> Outcome {
    for stops in [false, true] {
        let mut way = Way::open(stops)?;
        let work: Action = format!("developer/work/{}/{ROW}", way.case.task).parse()?;
        let review = Action::review("developer", pull(URL).into());
        let (chat, kept) = (way.file(DEV), way.stored(&work)?);
        way.writes("08:00", takes(ROW))?;
        let answer = way
            .duty
            .home
            .cache("co/answers")
            .join(RUNS)
            .join("1-1.json");
        fs::create_dir_all(answer.parent().ok_or("a folder")?)?;
        fs::write(&answer, "an answer of `co code` that waits")?;
        way.writes(
            "09:10",
            PrRow {
                url: pull(URL).into(),
                row: ROW.to_owned(),
                beside: Vec::new(),
            },
        )?;
        let talk = fs::read_to_string(&chat)?;
        way.message("09:11")?;
        let [brought, first, _] = way.hears()?;
        assert_eq!(brought, first);

        way.reads(&["09:20"])?;
        let tells = way.goes("09:21", Some((&chat, &kept)))?;
        let [tell] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert_eq!(tell.address, DEV);
        assert!(
            tell.text.contains(&format!("`co pr take {URL}`")),
            "{}",
            tell.text
        );
        assert_eq!(fs::read_to_string(&kept)?, talk);
        assert!(!fs::read_to_string(&chat)?.contains("the work"));
        assert!(!answer.exists(), "it waits for the work");
        assert_eq!(way.knows()?, slice::from_ref(&review));
        assert_eq!(way.case.roster()?.begun_for(DEV), Some(&review));
        assert_eq!(way.lies(&work, &[])?, Some(LiesAt::WithOthers), "not begun");

        way.message("09:29")?;
        let [brought, first, _] = way.hears()?;
        assert_eq!(brought, first, "the review had none before");
        way.turn(DEV, "09:30", "the review")?;
        assert!(way.runs_in_chat(&review, &NO_REVIEW)?);
        way.message("09:31")?;
        way.writes(
            "09:32",
            Verdict {
                act: Some(VerdictAct::Review),
                ..verdict_of("developer", Decision::Approve)
            },
        )?;
        way.reads(&[])?;
        let read = fs::read_to_string(&chat)?;
        way.writes(
            "09:33",
            WentBack {
                row: ROW.to_owned(),
                leaves: RUNS.to_owned(),
            },
        )?;
        let kept_review = way.stored(&review)?;
        let tells = way.goes("09:34", Some((&chat, &kept_review)))?;
        let [tell] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert_eq!(tell.address, DEV);
        let take = format!("`co take {} {ROW}`", way.case.task);
        assert!(tell.text.contains(&take), "{}", tell.text);
        assert_eq!(fs::read_to_string(&chat)?, talk);
        assert_eq!(fs::read_to_string(&kept_review)?, read);
        assert!(!way.runs_in_chat(&review, &NO_REVIEW)?);
        assert!(!kept.exists());
        assert!(answer.exists(), "the work has it again");
        assert_eq!(way.knows()?, slice::from_ref(&work));
        let [brought, _, again] = way.hears()?;
        assert!(brought.contains("The page needs a title."), "{brought}");
        assert_eq!(brought, again, "the work had some before");

        way.turn(DEV, "09:40", "the work goes on")?;
        let (own, peers) = (way.file(PEER), fs::read_to_string(way.file(PEER))?);
        assert_eq!(way.goes("10:15", None)?, [], "its cache holds it for long");
        let tells = way.goes("10:21", None)?;
        let [tell] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert_eq!(tell.address, PEER);
        assert!(tell.text.contains(&review.to_string()), "{}", tell.text);
        assert_eq!(fs::read_to_string(&own)?, read);
        assert!(!kept_review.exists());
        assert_eq!(way.lies(&review, &[])?, None, "it is lent");
        way.turn(PEER, "10:22", "the summary")?;
        let summed = fs::read_to_string(&own)?;
        assert_eq!(way.goes("10:23", None)?, []);
        assert_eq!(fs::read_to_string(&own)?, peers);
        assert_eq!(fs::read_to_string(&kept_review)?, summed);
        assert!(!way.runs_in_chat(&review, &NO_REVIEW)?);

        let words = [
            "the work goes on",
            "the review",
            "the summary",
            "the peer's own",
        ];
        for words in words {
            assert_eq!(way.holding(words)?, 1, "{words}");
        }
        assert_eq!(way.knows()?, [work]);
    }
    Ok(())
}

/// The author takes the next row, at which a message waits, and reads one more in the conversation that it leaves. Breaks: have
/// that conversation read what waits at the next row; bring that twice, or never; or name what it read after its take by the
/// number alone.
#[test]
fn what_waits_at_a_row_is_read_in_the_conversation_of_that_row() -> Outcome {
    let mut way = Way::open(false)?;
    let task = way.case.task.clone();
    let next: Action = format!("developer/work/{task}/Wire").parse()?;
    let taken = "dry-developer (took; was free (developer))";
    let plan = format!(
        "| row | owner | state |\n|---|---|---|\n| **{ROW}. one** | {taken} | open |\n| **Wire. two** | {taken} | open |\n"
    );
    fs::write(way.case.folder.root().join(&task).join("plan.md"), plan)?;
    way.writes("08:00", takes(ROW))?;
    way.message_at("09:12", &next, "before the take")?;
    assert_eq!(way.unread()?, [""; 0]);
    let Body::Taken(took) = takes("Wire") else {
        return Err("a take".into());
    };
    let took = Taken {
        leaves: Some(RUNS.to_owned()),
        ..*took
    };
    way.writes("09:20", took)?;
    assert_eq!(way.unread()?, [""; 0], "its chat is not there yet");
    way.message("09:21")?;
    way.hears()?;
    way.message_at("09:22", &next, "after the take")?;
    assert_eq!(way.unread()?, [""; 0]);

    let tells = way.goes("09:23", None)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert!(
        tell.text.contains("\n> The page needs a title."),
        "{}",
        tell.text
    );
    assert!(!tell.text.contains("co msg show"), "{}", tell.text);
    assert_eq!(way.unread()?, ["before the take", "after the take"]);
    way.hears()?;
    assert_eq!(way.unread()?, [""; 0], "each is read once");
    Ok(())
}
