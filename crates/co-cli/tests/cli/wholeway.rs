//! The whole way of a piece of work between conversations, over the daemon's own look at the chats, their processes and their
//! files. No model, request or code stands behind it.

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

use co_cli::cmd::daemon::{
    exchanging::{
        ChatProcesses,
        LiveChats,
    },
    hearing::StoreHearing,
};
use co_core::{
    At,
    Build,
    ChangeName,
    Decision,
    Home,
    Pid,
    PrRow,
    Refusal,
    SessionRecord,
    SystemClock,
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
use co_messages::messages::record::{
    MessageId,
    Record,
    Sent,
};
use co_store::{
    action::{
        Act,
        Action,
    },
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
};
use co_watch::{
    calls::{
        Followed,
        OpenSeat,
    },
    conversations::{
        Conversations,
        exchange::{
            Chats,
            Exchange,
            Next,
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
/// The row of the author.
const ROW: &str = "Page";
/// The cache of a conversation ends an hour after its last call, and it is summed up in the last ten minutes of it.
const REST: &str = "for = []\nafter = 13\nlatest = 15\n[rest]\nover = 1000\ncached = \"1h\"\nsummed_before = \"10m\"\n";
/// More passes than any move has steps.
const PASSES: usize = 200;

/// The moment `time` of the day of the test.
fn at(time: &str) -> Outcome<At> {
    Ok(format!("2026-02-02T{time}:00+00:00").parse()?)
}

/// Where the daemon stops.
#[derive(Default)]
struct Stop {
    /// How many more asks of the chats are answered; none where it does not stop.
    left: Option<usize>,
    /// Whether it stopped.
    stopped: bool,
    /// The conversation that leaves its chat once the process of that ended, and where it goes: the staff log does not say so.
    away: Option<(PathBuf, PathBuf)>,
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
    fn next(&self) -> Result<Vec<Next>, Refusal> {
        self.asked()?.next()
    }

    fn keeps(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.asked()?.keeps(session)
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
            let Some((file, stored)) = stop.away.take() else {
                return Ok(());
            };
            fs::rename(file, stored).map_err(Refusal::of)?;
        }
        stop.stopped = true;
        Err(Refusal::new("the daemon stopped"))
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
        case.logs(Change::Hired {
            at: BEGAN.parse()?,
            session: PEER.to_owned(),
            name: "dry-peer".to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        })?;
        case.logs(Change::Began(Began {
            at: BEGAN.parse()?,
            session: PEER.to_owned(),
            conversation: PEER_RUNS.to_owned(),
            empty: true,
        }))?;
        case.logs(Change::Holds(Holds {
            at: BEGAN.parse()?,
            session: PEER.to_owned(),
            conversation: PEER_RUNS.to_owned(),
            actions: Vec::new(),
            begun: false,
            given: Vec::new(),
        }))?;
        let home = Home::at(case.home.path());
        let hearing =
            StoreHearing::of(&home, Arc::clone(&case.staff), Arc::new(SystemClock));
        let chats = LiveChats {
            looks: case.looks(),
            board: case.board.clone(),
            processes: ChatProcesses {
                hearing: Arc::new(hearing),
                home: home.clone(),
            },
        };
        let duty = Exchange {
            store: Arc::clone(case.folder.shared()),
            id: StoreId::of(case.folder.root())?,
            home,
            build,
            chats: Stops {
                chats,
                stop: Mutex::default(),
            },
            noted: Vec::new(),
            rung: Bell::hung().1,
            waits: false,
            ends: None,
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
            let file = way.file(member);
            fs::create_dir_all(file.parent().ok_or("a folder")?)?;
            fs::write(file, "")?;
            way.turn(member, "09:00", words)?;
        }
        Ok(way)
    }

    /// Where the chat of `member` reads its conversation.
    fn file(&self, member: &str) -> PathBuf {
        let name = match member {
            DEV => RUNS,
            _ => PEER_RUNS,
        };
        let projects = self.duty.home.claude_projects();
        projects.join("-dev").join(format!("{name}.jsonl"))
    }

    fn stored(&self, action: &Action) -> Outcome<PathBuf> {
        let Exchange {
            home, id, build, ..
        } = &self.duty;
        Ok(Conversations::of(home, id, build)?.stored(action))
    }

    /// The chat of `member` starts where no process of it runs, and a turn with `words` at `time` runs there and ends.
    fn turn(&mut self, member: &str, time: &str, words: &str) -> Outcome {
        if !self.duty.chats.chats.processes.runs(member)? {
            self.starts(member)?;
        }
        let mut file = OpenOptions::new().append(true).open(self.file(member))?;
        let at = at(time)?;
        writeln!(
            file,
            r#"{{"type":"user","uuid":"p-{time}","timestamp":"{at}","origin":{{"kind":"plugin"}},"message":{{"content":"Go on."}}}}"#
        )?;
        writeln!(
            file,
            r#"{{"type":"assistant","uuid":"a-{time}","timestamp":"{at}","message":{{"content":[{{"type":"text","text":"{words}"}}],"usage":{{"input_tokens":70000}}}}}}"#
        )?;
        Ok(())
    }

    fn starts(&mut self, member: &str) -> Outcome {
        let process = Process(Command::new("sleep").arg("600").spawn()?);
        let pid = i32::try_from(process.0.id())?;
        self.processes.push(process);
        let own = Pid(pid).read().ok_or("a process")?;
        let conversation = match member {
            DEV => RUNS,
            _ => PEER_RUNS,
        };
        let record = SessionRecord {
            pid: Some(pid),
            proc_start: Some(own.start().started),
            session_id: Some(conversation.to_owned()),
            host_session_id: Some(member.to_owned()),
            status: Some("idle".to_owned()),
            cwd: Some("/work/dev".to_owned()),
            ..SessionRecord::default()
        };
        let records = self.duty.home.claude_sessions();
        fs::create_dir_all(&records)?;
        fs::write(
            records.join(format!("{pid}.json")),
            serde_json::to_vec(&record)?,
        )?;
        Ok(())
    }

    /// The reviews that the author has, of its own request, each since a time.
    fn reads(&self, since: &[&str]) -> Outcome {
        let change = ChangeName::from(pull(URL));
        let mut seats = Vec::new();
        for time in since {
            let seat = format!(
                r#"{{"group":["developer"],"name":null,"since":"{}"}}"#,
                at(time)?
            );
            let mut seat: OpenSeat = serde_json::from_str(&seat)?;
            seat.to = Some(DEV.to_owned());
            seat.wrote = BTreeSet::from([DEV.to_owned()]);
            seat.act = Some(Act::Review {
                change: change.clone(),
                seat: None,
            });
            seats.push(seat);
        }
        let followed = Followed {
            task: self.case.task.clone(),
            author: DEV.to_owned(),
            seats,
            ..Followed::default()
        };
        self.case
            .board
            .show(BTreeMap::from([(change, followed)]), BTreeMap::new());
        Ok(())
    }

    /// The author writes `body` into the task's log at `time`.
    fn writes(&self, time: &str, body: impl Into<co_core::Body>) -> Outcome {
        let folder = &self.case.folder;
        folder.clock().set(at(time)?.into());
        folder.append(&self.case.task, &session(DEV), body.into(), None)?;
        Ok(())
    }

    /// The peer writes to the author at `time`.
    fn message(&self, time: &str) -> Outcome<MessageId> {
        let room = &self.case.room;
        let id = room.read(|mailroom| mailroom.next_id());
        room.add(vec![Record::Sent(Sent {
            id,
            at: at(time)?,
            sender: PEER.to_owned(),
            name: "dry-peer".to_owned(),
            to: vec![DEV.to_owned()],
            address: "dry-developer".to_owned(),
            text: "The page needs a title.".to_owned(),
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
        })])?;
        Ok(id)
    }

    fn unread(&self) -> Vec<MessageId> {
        let room = &self.case.room;
        room.read(|mailroom| mailroom.inbox(DEV).unread().map(|sent| sent.id).collect())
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
            self.duty.chats.stop().away = Some((file.to_owned(), stored.to_owned()));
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
            let (stopped, is_away) = (stop.stopped, stop.away.is_none());
            drop(stop);
            if stopped {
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

/// The author hands its row in, reviews its own request, and goes back to the row with a message that it has not read. The review's
/// conversation is summed up in the peer's chat before its cache ends. Breaks: review over the memory of the work; go back
/// to an empty conversation, or without the message; let the author's chat, or none, sum the review up; keep it in the peer's
/// chat; or lose or double a conversation where the daemon stops on the way.
#[test]
fn a_piece_goes_its_whole_way_also_where_the_daemon_stops() -> Outcome {
    for stops in [false, true] {
        let mut way = Way::open(stops)?;
        let work: Action = format!("developer/work/{}/{ROW}", way.case.task).parse()?;
        let review = Action::review("developer", pull(URL).into());
        let (chat, kept) = (way.file(DEV), way.stored(&work)?);
        way.writes("08:00", takes(ROW))?;
        way.writes(
            "09:10",
            PrRow {
                url: pull(URL).into(),
                row: ROW.to_owned(),
                beside: Vec::new(),
            },
        )?;
        let talk = fs::read_to_string(&chat)?;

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
        assert_eq!(way.knows()?, slice::from_ref(&review));
        assert_eq!(way.case.roster()?.begun_for(DEV), Some(&review));

        way.turn(DEV, "09:30", "the review")?;
        let message = way.message("09:31")?;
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
        assert!(!kept.exists());
        assert_eq!(way.knows()?, slice::from_ref(&work));
        assert_eq!(way.unread(), [message]);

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
        way.turn(PEER, "10:22", "the summary")?;
        let summed = fs::read_to_string(&own)?;
        assert_eq!(way.goes("10:23", None)?, []);
        assert_eq!(fs::read_to_string(&own)?, peers);
        assert_eq!(fs::read_to_string(&kept_review)?, summed);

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
        assert_eq!(way.unread(), [message]);
    }
    Ok(())
}
