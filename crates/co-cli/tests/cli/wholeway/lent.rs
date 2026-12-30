//! A whole loan of a conversation, with the program that the hooks of its chat start and the daemon's own answers to them.

use co_cli::cmd::daemon::hearing::StoreHearing;
use co_core::{
    MemberName,
    RunRef,
    daemon::{
        Handler,
        Reply,
        Request,
    },
};
use co_fixtures::clock::StoppedAt;
use co_messages::{
    answer::Served,
    envelope::{
        EndedRoute,
        LentRoute,
        PostRoute,
        PromptRoute,
        StandsRoute,
    },
    files::Files,
    messages::record::{
        EXCHANGE,
        Switch,
        Teller,
    },
    msg::{
        decisions::StoreDecisions,
        delivered::Deliveries,
        prompt::{
            Prompting,
            Starts,
        },
        reads::Reading,
        stamps::Stamps,
        stands::Standing,
    },
    queue::OpenRoute,
};
use co_store::settings::Settings;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;

use super::*;
use crate::{
    member::Member,
    ran::Ran,
    stand_in::{
        Answer,
        StandIn,
    },
    writes::{
        CALLER,
        Seat,
    },
};

/// More calls than a loan may ever take.
const CALLS: usize = 9;

/// Hears of no run.
struct Untold;

impl Starts for Untold {
    fn started(&self, _: &MemberName, _: &BTreeSet<RunRef>) {}
}

/// A line of a transcript, as Claude Code writes it.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line<'a> {
    User {
        uuid: &'a str,
        timestamp: At,
        message: Said<'a>,
    },
    Attachment {
        attachment: Added<'a>,
    },
    Assistant {
        uuid: &'a str,
        timestamp: At,
        message: Said<'a>,
    },
}

#[derive(Serialize)]
struct Said<'a> {
    id: &'a str,
    content: &'a str,
}

/// The text that a hook added.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Added<'a> {
    HookAdditionalContext { content: [&'a str; 1] },
}

/// What a hook prints.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HookSaid {
    hook_specific_output: Adds,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Adds {
    additional_context: String,
}

impl Way {
    /// Answers what the hooks of the peer's chat ask the daemon, at the moment `time`, for as long as the test runs.
    fn serves(&self, time: &str) -> Outcome {
        let Case {
            folder,
            home,
            room,
            staff,
            ..
        } = &self.case;
        let reading = folder.shared().reading();
        let clock = Arc::new(StoppedAt(at(time)?.into()));
        let user = Home::at(home.path());
        let hearing = Arc::new(StoreHearing::of(&user, Arc::clone(staff), clock.clone()));
        let deliveries = Arc::new(Deliveries::open(
            home.path().join("state").join(Deliveries::FILE),
            user.claude_projects(),
        ));
        let decisions = StoreDecisions::of(
            Arc::clone(reading),
            Arc::clone(staff),
            Settings::of(&self.duty.build)?,
            Arc::clone(room),
            clock.clone(),
        );
        let prompting = Prompting {
            room: Arc::clone(room),
            staff: Arc::clone(staff) as _,
            hearing: hearing.clone(),
            deliveries: Arc::clone(&deliveries),
            begun: Arc::default(),
            decisions: Arc::new(decisions),
            starts: Arc::new(Untold),
            stamps: Arc::new(Stamps::of(home.path().join("settings.json"))),
            files: Files::beside(home.path()),
            clock: clock.clone(),
        };
        let reads = Reading {
            room: Arc::clone(room),
            staff: Arc::clone(staff) as _,
            owing: Arc::clone(staff) as _,
            deliveries,
            files: Files::beside(home.path()),
            clock,
        };
        let standing = Standing {
            store: Arc::clone(reading),
            stops: hearing,
        };
        let peer = || Arc::new(Seat(Some(PEER)));
        let handlers: Vec<Box<dyn Handler>> = vec![
            Box::new(Served::<PostRoute, _>::of(prompting.clone(), peer())),
            Box::new(Served::<PromptRoute, _>::of(prompting, peer())),
            Box::new(Served::<OpenRoute, _>::of(reads.clone(), peer())),
            Box::new(Served::<LentRoute, _>::of(reads.clone(), peer())),
            Box::new(Served::<EndedRoute, _>::of(reads, peer())),
            Box::new(Served::<StandsRoute, _>::of(standing, peer())),
        ];
        let stand_in = StandIn {
            home: home.path(),
            tasks: folder.root(),
        };
        stand_in.serve(move |asked: Request<Box<RawValue>>| {
            let route = asked.route.as_str();
            let mut serving = handlers.iter();
            match serving.find(|one| one.routes().contains(&route)) {
                Some(one) => match one.handle(&CALLER, route, &asked.ask) {
                    Reply::Answer(answer) => Answer::of(&answer),
                    Reply::Refused(why) => Answer::refused(&why),
                },
                None => Answer::refused("no such route"),
            }
        });
        Ok(())
    }

    /// `co <args>` in the peer's chat, with `input`.
    fn co(&self, args: &[&str], input: &str) -> Outcome<Ran> {
        let peer = Member {
            home: self.case.home.path(),
            store: self.case.folder.root(),
            session: PEER,
        };
        let ran = peer.co(PEER_RUNS, args, input);
        assert_eq!(ran.code, Some(0), "{args:?}: {} {}", ran.out, ran.err);
        Ok(ran)
    }

    /// What the hook of a prompt adds in the peer's chat.
    fn prompted(&self) -> Outcome<String> {
        let input = format!(
            r#"{{"hook_event_name":"UserPromptSubmit","session_id":"{PEER_RUNS}","prompt":"Go on."}}"#
        );
        Ok(self.co(&["hook", "prompt"], &input)?.out)
    }

    /// What holds the peer's turn, that a hook `kept_going` before or not; nothing where it ends.
    fn held(&self, kept_going: bool) -> Outcome<String> {
        let input = format!(
            r#"{{"hook_event_name":"Stop","session_id":"{PEER_RUNS}","stop_hook_active":{kept_going}}}"#
        );
        Ok(self.co(&["hook", "stop"], &input)?.out)
    }

    /// The peer's transcript goes on with `lines`.
    fn transcribes(&self, lines: &[Line<'_>]) -> Outcome {
        let mut file = OpenOptions::new().append(true).open(self.file(PEER))?;
        for line in lines {
            writeln!(file, "{}", serde_json::to_string(line)?)?;
        }
        Ok(())
    }
}

/// The peer has an ask that it read and did not answer, and gets a message by name, and a row with one at it, while its
/// chat holds the author's conversation.
/// Breaks: hold the turn, or the summary, for that ask; bring a message to the lent conversation, or take it as read there; or
/// keep any of it from the peer's own one.
#[test]
fn a_loan_costs_its_chat_two_calls() -> Outcome {
    let mut way = Way::open(false)?;
    let task = way.case.task.clone();
    let work: Action = format!("developer/work/{task}/{ROW}").parse()?;
    let taken = "dry-developer (took; was free (developer))";
    let plan = format!(
        "| row | owner | state |\n|---|---|---|\n| **{ROW}. one** | {taken} | open |\n| **Wire. two** | {taken} | open |\n"
    );
    let planned = way.case.folder.root().join(&task).join("plan.md");
    fs::write(&planned, &plan)?;
    way.writes("08:00", takes(ROW))?;
    let gate = Switch {
        by: DEV.to_owned(),
        at: at("08:01")?,
    };
    way.case.room.add(vec![Record::Gated(gate)])?;
    let to_peer = |way: &Way, time: &str, text: &str| -> Outcome<MessageId> {
        let sent = Sent {
            sender: DEV.to_owned(),
            to: vec![PEER.to_owned()],
            address: "dry-peer".to_owned(),
            asks_back: true,
            ..way.written(time, text)?
        };
        let id = sent.id;
        way.case.room.add(vec![Record::Sent(sent)])?;
        Ok(id)
    };
    let owed = to_peer(&way, "09:01", "Which colour?")?;
    way.case.room.mark_read(PEER, &[owed], at("09:02")?)?;
    let Body::Taken(took) = takes("Wire") else {
        return Err("a take".into());
    };
    let took = Taken {
        leaves: Some(RUNS.to_owned()),
        ..*took
    };
    way.writes("09:20", took)?;
    way.goes("09:22", None)?;

    let tells = way.goes("09:51", None)?;
    let [ask] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(ask.address, PEER);
    let asks = Sent {
        sender: "co-watch".to_owned(),
        name: "co-watch".to_owned(),
        to: vec![PEER.to_owned()],
        teller: Some(Teller {
            duty: EXCHANGE.to_owned(),
            of: None,
        }),
        ..way.written("09:51", &ask.text)?
    };
    way.case.room.add(vec![Record::Sent(asks)])?;
    let unread = to_peer(&way, "09:51", "The lamp is out.")?;
    let lamp: Action = format!("developer/work/{task}/Lamp").parse()?;
    let given = "| **Lamp. three** | dry-peer (took; was free (developer)) | open |\n";
    fs::write(&planned, plan + given)?;
    let Body::Taken(took) = takes("Lamp") else {
        return Err("a take".into());
    };
    let took = Taken {
        member: PEER.to_owned(),
        name: "dry-peer".to_owned(),
        ..*took
    };
    let folder = &way.case.folder;
    folder.append(&task, &session(PEER), took.into(), None)?;
    way.case.logs(Change::Holds(Holds {
        at: at("09:51")?,
        session: PEER.to_owned(),
        conversation: PEER_RUNS.to_owned(),
        actions: vec![lamp.clone()],
        begun: false,
        given: Vec::new(),
    }))?;
    way.message_at("09:51", &lamp, "The wick is short.")?;
    way.unread()?;
    let waits = way.case.room.read(|mailroom| {
        let unread = mailroom.inbox(PEER).unread();
        unread.map(|sent| sent.text.clone()).collect::<Vec<_>>()
    });
    let own = ["The lamp is out.", "The wick is short."];
    assert_eq!(waits, [ask.text.as_str(), own[0], own[1]]);
    way.serves("09:52")?;

    let brought = way.prompted()?;
    assert!(brought.contains(&work.to_string()), "{brought}");
    for own in own {
        assert!(!brought.contains(own), "{own}: {brought}");
    }
    let output: HookSaid = serde_json::from_str(&brought)?;
    let added = output.hook_specific_output.additional_context;
    way.starts(PEER)?;
    way.transcribes(&[
        Line::User {
            uuid: "p-1",
            timestamp: at("09:52")?,
            message: Said {
                id: "",
                content: "Go on.",
            },
        },
        Line::Attachment {
            attachment: Added::HookAdditionalContext { content: [&added] },
        },
        Line::Assistant {
            uuid: "a-1",
            timestamp: at("09:52")?,
            message: Said {
                id: "m-1",
                content: "I write it.",
            },
        },
    ])?;
    let written = ["summary", &work.to_string(), "--body-file", "-"];
    way.co(&written, "The page stands but for its title.")?;
    let mut calls = 1;
    while calls < CALLS {
        calls += 1;
        if way.held(calls > 2)?.is_empty() {
            break;
        }
    }
    assert_eq!(calls, 2, "the summary, and the words that end the turn");

    assert_eq!(way.goes("09:53", None)?, [], "it read nothing of its own");
    way.unread()?;
    assert!(fs::read_to_string(way.file(PEER))?.contains("the peer's own"));
    let brought = way.prompted()?;
    for own in own {
        assert!(brought.contains(own), "{own}: {brought}");
    }
    let held = way.held(false)?;
    for id in [owed, unread] {
        assert!(held.contains(&id.to_string()), "{id}: {held}");
    }
    Ok(())
}
