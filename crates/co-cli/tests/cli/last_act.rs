//! The end of a turn with its last act, as `co hook post` tells Claude Code of it.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    io::Write as _,
    mem,
    process::{
        self,
        Command,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_cli::cmd::hook::{
    lines::Lines,
    post::Conversation,
};
use co_core::{
    Home,
    TaskId,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::member_name;
use co_messages::{
    envelope::{
        EndedRoute,
        PostAsk,
        PostRoute,
        Posted,
        Sort,
        StandsRoute,
    },
    messages::record::Wake,
    msg::shown::Shown,
    queue::{
        Item,
        OpenRoute,
    },
};
use co_review::fresh::{
    FreshRoute,
    Over,
    TookRow,
};
use co_session::session::Thread;
use co_watch::calls::HearRoute;
use jiff::Timestamp;
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use tempfile::TempDir;

use crate::{
    msg::received,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The conversation whose calls these are.
const CONVERSATION: &str = "5f1c-a7";
/// A call that is the turn's last act.
const LAST: &str = "cd /work && co pr hand https://github.com/acme/shop/pull/7 --last";
/// What each call prints: the link of a workflow's run.
const RUN: &str = "https://github.com/acme/shop/actions/runs/7";

/// What Claude Code reads of the hook.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    #[serde(rename = "continue")]
    goes_on: Option<bool>,
    hook_specific_output: Option<Added>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    additional_context: Option<String>,
}

/// How long the call took whose hook runs.
const TOOK: Duration = Duration::from_secs(60);

/// What a hook asks the daemon.
#[derive(Deserialize)]
#[serde(untagged)]
enum Ask {
    Post(PostAsk),
    Other(IgnoredAny),
}

/// A member's home and the company's store.
struct Desk {
    home: TempDir,
    tasks: TempDir,
    /// The routes that the daemon was asked, in this order.
    asked: Arc<Mutex<Vec<String>>>,
    /// What leaves the member's conversation to nobody, as the daemon says.
    due: Arc<Mutex<Option<Over>>>,
    /// What it was asked for messages, in this order.
    posts: Arc<Mutex<Vec<PostAsk>>>,
    /// What it brings; it answers no ask for messages where that is none.
    brings: Arc<Mutex<Option<Posted>>>,
    /// Whether the input of a call names the transcript, without which nothing stands behind an output.
    is_transcribed: bool,
}

/// What the daemon says of a review that is open to the member.
const REVIEW: &str = "A review waits for you: https://github.com/acme/shop/pull/8";

impl Desk {
    /// The desk whose daemon names `open` as the member's queue; without a daemon where it is none.
    fn open(open: Option<Vec<Item>>) -> Outcome<Desk> {
        Desk::with(open, None)
    }

    /// The same, whose daemon offers `review` to the member.
    fn with(open: Option<Vec<Item>>, review: Option<&'static str>) -> Outcome<Desk> {
        let desk = Desk {
            home: short_home(),
            tasks: tempfile::tempdir()?,
            asked: Arc::default(),
            due: Arc::default(),
            posts: Arc::default(),
            brings: Arc::default(),
            is_transcribed: false,
        };
        fs::create_dir_all(desk.tasks.path().join("T-0001"))?;
        if let Some(open) = open {
            let stand_in = StandIn {
                home: desk.home.path(),
                tasks: desk.tasks.path(),
            };
            let (asked, due) = (Arc::clone(&desk.asked), Arc::clone(&desk.due));
            let posts = Arc::clone(&desk.posts);
            let brings = Arc::clone(&desk.brings);
            stand_in.serve(move |request: Request<Ask>| {
                let answer = match request.route.as_str() {
                    OpenRoute::NAME => Answer::of(&open),
                    StandsRoute::NAME => Answer::of(&None::<String>),
                    EndedRoute::NAME => Answer::of(&()),
                    HearRoute::NAME => Answer::of(&review),
                    FreshRoute::NAME => Answer::of(&*due.lock().expect("what is due")),
                    PostRoute::NAME => match &*brings.lock().expect("what comes") {
                        Some(posted) => Answer::of(posted),
                        None => Answer::refused("no such route"),
                    },
                    _ => Answer::refused("no such route"),
                };
                asked.lock().expect("the routes").push(request.route);
                if let Ask::Post(post) = request.ask {
                    posts.lock().expect("the posts").push(post);
                }
                answer
            });
        }
        Ok(desk)
    }

    /// The routes asked since the last call of this.
    fn asked(&self) -> Vec<String> {
        mem::take(&mut *self.asked.lock().expect("the routes"))
    }

    /// Notes that the last act went through so long `ago`.
    fn went_through(&self, ago: Duration) -> Outcome {
        let lines = Lines::of(&Home::at(self.home.path()));
        let conversation: Conversation = CONVERSATION.parse()?;
        Ok(lines.note_last(&conversation, Timestamp::now() - ago)?)
    }

    /// The chat goes on with a row in another conversation.
    fn moves(&self) -> Outcome {
        let took = Over::Took(TookRow {
            row: "T-0001/Page".parse()?,
            at: Timestamp::UNIX_EPOCH.into(),
        });
        *self.due.lock().expect("what is due") = Some(took);
        Ok(())
    }

    /// What `co hook prompt` says beside `prompt`, as it stands.
    fn prompted(&self, prompt: &str) -> Outcome<String> {
        let input = format!(
            r#"{{"session_id":"{CONVERSATION}","hook_event_name":"UserPromptSubmit","prompt":"{prompt}"}}"#
        );
        Ok(String::from_utf8(self.runs("prompt", &input)?)?)
    }

    /// What `hook` says after `command`, called by the subagent `agent` or on the main thread.
    fn says(&self, hook: &str, command: &str, agent: Option<&str>) -> Outcome<Said> {
        let agent = agent.map_or_else(String::new, |id| format!(r#""agent_id":"{id}","#));
        let transcript = match self.is_transcribed {
            true => r#""transcript_path":"/work/a.jsonl","#,
            false => "",
        };
        let input = format!(
            r#"{{"session_id":"{CONVERSATION}",{transcript}{agent}"hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"toolu_1","duration_ms":{},"tool_input":{{"command":"{command}"}},"tool_response":{{"stdout":"{RUN}"}}}}"#,
            TOOK.as_millis()
        );
        let said = self.runs(hook, &input)?;
        match said.is_empty() {
            true => Ok(Said::default()),
            false => Ok(serde_json::from_slice(&said)?),
        }
    }

    /// What `hook` prints for `input`.
    fn runs(&self, hook: &str, input: &str) -> Outcome<Vec<u8>> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", hook])
            .env("HOME", self.home.path())
            .env("CO_STORE", self.tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_developer")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        Ok(child.wait_with_output()?.stdout)
    }

    /// Whether the turn goes on after `command`, as [`Desk::says`] of the hook of a call that worked.
    fn goes_on(&self, command: &str, agent: Option<&str>) -> Outcome<bool> {
        Ok(self.says("post", command, agent)?.goes_on.unwrap_or(true))
    }
}

/// Breaks, each in turn: end the turn after a call that did not go through, one that runs beside the last act, or a subagent's; or
/// keep the note, so that the next last act ends the turn though it was refused.
#[test]
fn a_turn_ends_with_its_last_act_once_that_went_through() -> Outcome {
    let desk = Desk::open(Some(Vec::new()))?;
    assert!(desk.goes_on(LAST, None)?, "it was refused");

    desk.went_through(Duration::ZERO)?;
    assert!(desk.goes_on("ls", None)?, "beside it");
    assert!(desk.goes_on(LAST, Some("a91"))?, "a subagent's");
    assert!(!desk.goes_on(LAST, None)?);
    assert!(desk.goes_on(LAST, None)?, "the next one");
    Ok(())
}

/// Breaks: read a command line up to its first `<<` alone, and a verdict behind the form that the same call fills in ends no turn; or
/// take the option for one in a text, in quotes or in a comment; or end a
/// `$'…'` at the quote that a backslash keeps, or begin a text at the shift of a sum in quotes.
#[test]
fn a_last_act_behind_a_text_ends_the_turn() -> Outcome {
    let verdict = "co verdict https://github.com/acme/shop/pull/7 --last";
    let ends = [
        format!("cat > form.json <<'E'\n{{\"it's\": \"a (\"}}\nE\n{verdict}"),
        format!(
            "cat <<-\"E\" > a && cat <<F > b\n\tone\n\tE\ntwo\nF\n{verdict} | tail -3"
        ),
        format!("git commit -m \"$(cat <<'E'\nIt says \"no\nE\n)\" && {verdict}"),
        format!("n=$((1 << 2)); cat <<< word # don't\n{verdict}"),
        format!("echo \"$((1 << 2)) and $(((1 + 2) << 3))\"\n{verdict}"),
        format!(r"echo $'it\'s' && {verdict}"),
        "co msg send dev-2 --re M-0001 --last --body-file - <<'E'\nYes.\nE".to_owned(),
    ];
    let goes_on = [
        format!("cat > a.md <<'E'\n{verdict}\nE\nls"),
        format!("cat > a.md <<'E'\n{verdict}"),
        format!("echo '{verdict}'; echo \"{verdict}\""),
        format!("ls # {verdict}"),
        format!(r"echo $'it\'s; {verdict}'"),
    ];
    let cases = ends.iter().map(|line| (line, false));
    for (line, stays) in cases.chain(goes_on.iter().map(|line| (line, true))) {
        let desk = Desk::open(Some(Vec::new()))?;
        desk.went_through(Duration::ZERO)?;
        let quoted = serde_json::to_string(line)?;
        let command = quoted.trim_start_matches('"').strip_suffix('"');
        let command = command.ok_or("a quoted text")?;
        assert_eq!(desk.goes_on(command, None)?, stays, "{line}");
    }
    Ok(())
}

/// Breaks: take the note of an earlier call, which ran in the background, for that of one that was refused; or leave the note of a
/// call that failed behind its act.
#[test]
fn a_note_that_no_hook_took_ends_no_later_turn() -> Outcome {
    let desk = Desk::open(Some(Vec::new()))?;
    desk.went_through(TOOK * 2)?;
    assert!(desk.goes_on(LAST, None)?, "of an earlier call");
    desk.went_through(Duration::ZERO)?;
    desk.says("failed", LAST, None)?;
    assert!(desk.goes_on(LAST, None)?, "of a failed one");
    Ok(())
}

/// Claude Code runs no Stop hook behind such an end. Breaks: end the turn over what the Stop hook would hold it for, without a
/// word of it; or end it where nobody can say what that is.
#[test]
fn a_last_act_ends_no_turn_that_the_stop_hook_would_hold() -> Outcome {
    let ask = Item::Ask {
        id: "M-0001".parse()?,
        from: member_name("dev-2"),
        at: "2026-12-17T18:00:00+00:00".parse()?,
        review: None,
        left: Vec::new(),
    };
    let task: TaskId = "T-0001".parse()?;
    for (open, review, named) in [
        (vec![Item::Learned { task }], None, "T-0001"),
        (vec![ask], None, "M-0001"),
        (Vec::new(), Some(REVIEW), REVIEW),
    ] {
        let desk = Desk::with(Some(open), review)?;
        desk.went_through(Duration::ZERO)?;
        let said = desk.says("post", LAST, None)?;
        assert_eq!(said.goes_on, None, "{named}");
        let added = said
            .hook_specific_output
            .and_then(|said| said.additional_context);
        let added = added.ok_or("it says nothing of what is open")?;
        assert!(added.contains(named), "{added}");
    }

    let down = Desk::open(None)?;
    down.went_through(Duration::ZERO)?;
    assert!(down.goes_on(LAST, None)?);
    Ok(())
}

/// A call beside the last act brought a message, a notice too: its result stands in the transcript, and the model answered
/// nothing since. Breaks: end the turn over it; or say first that the turn ended, which counts it as read.
#[test]
fn a_message_that_a_call_beside_the_last_act_brought_is_read_first() -> Outcome {
    let desk = Desk::open(Some(vec![Item::Unread {
        id: "M-0001".parse()?,
        from: member_name("dev-2"),
        at: "2026-12-17T18:00:00+00:00".parse()?,
        wake: Wake::Ride,
        quiet: true,
        landed: Some("/work/transcript.jsonl".into()),
    }]))?;
    desk.went_through(Duration::ZERO)?;
    assert!(desk.goes_on(LAST, None)?);
    let asked = desk.asked();
    assert!(
        asked.iter().any(|route| route == OpenRoute::NAME),
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|route| route == EndedRoute::NAME),
        "{asked:?}"
    );
    Ok(())
}

/// A long notice stands behind the output of the last act itself. Break: look at the hook's own text alone, and the turn ends over
/// words that nobody read.
#[test]
fn a_message_behind_the_output_of_the_last_act_is_read_first() -> Outcome {
    let desk = Desk {
        is_transcribed: true,
        ..Desk::open(Some(Vec::new()))?
    };
    let log = desk.tasks.path().join("messages.jsonl");
    fs::write(&log, "")?;
    let notice = received("M-0001", Sort::Notice, &"The oven is cold. ".repeat(1_000));
    *desk.brings.lock().expect("what comes") = Some(Posted {
        shown: Shown {
            behind: vec![notice],
            ..Shown::default()
        },
        pending: true,
        log,
        end: 0,
        decisions: None,
        staff: None,
    });
    desk.went_through(Duration::ZERO)?;
    assert!(desk.goes_on(LAST, None)?);
    Ok(())
}

/// A rule whose file is too long for a hook stands behind the output of the last act itself. Break: look at the hook's own text
/// alone, and the turn ends over a rule that nobody read.
#[test]
fn a_rule_behind_the_output_of_the_last_act_is_read_first() -> Outcome {
    let desk = Desk {
        is_transcribed: true,
        ..Desk::open(Some(Vec::new()))?
    };
    let rules = desk.home.path().join(".claude/skills/rust-rules");
    fs::create_dir_all(&rules)?;
    fs::write(rules.join("SKILL.md"), "- No `unwrap`.\n".repeat(1_000))?;
    Lines::of(&Home::at(desk.home.path())).renew(CONVERSATION, Some("developer"))?;
    let command = format!("cargo check && {LAST}");
    for ends in [None, Some(false)] {
        desk.went_through(Duration::ZERO)?;
        let said = desk.says("post", &command, None)?;
        assert_eq!(said.goes_on, ends);
        let beside = said.hook_specific_output;
        assert_eq!(beside.and_then(|said| said.additional_context), None);
    }
    Ok(())
}

/// The session's mod has put an answer of `co code` behind the last act itself. Breaks: look at what the hook brings alone, and the
/// turn ends over code that nobody read; or go on for an answer whose session is gone, or for a subagent's.
#[test]
fn code_that_a_mod_put_behind_the_last_act_is_read_first() -> Outcome {
    let desk = Desk::open(Some(Vec::new()))?;
    let answers = Home::at(desk.home.path()).cache("co/answers");
    let answers = answers.join(CONVERSATION);
    fs::create_dir_all(&answers)?;
    let (own, gone) = (process::id(), i32::MAX.unsigned_abs());
    for (by, thread, goes_on) in [
        (own, Thread::Main, true),
        (own, Thread::Sub("a91".to_owned()), false),
        (gone, Thread::Main, false),
    ] {
        let thread = serde_json::to_string(&thread)?;
        let coming = answers.join(format!("1-1.taken-{by}"));
        let waits = format!(
            r#"{{"whose":{{"owed":{thread}}},"begins":{{"known_as":"","text":""}},"look":null,"text":"fn stop"}}"#
        );
        fs::write(&coming, waits)?;
        desk.went_through(Duration::ZERO)?;
        assert_eq!(desk.goes_on(LAST, None)?, goes_on, "{by}, {thread}");
        fs::remove_file(&coming).ok();
    }
    Ok(())
}

/// Claude Code runs the hook of a call that ends behind the last act, and the model reads nothing of it. Breaks: post the
/// messages there, where they count as delivered; or go on so where the turn did not end.
#[test]
fn a_call_that_ends_behind_the_last_act_is_told_no_message() -> Outcome {
    let desk = Desk::open(Some(Vec::new()))?;
    let is_posted = |desk: &Desk| -> Outcome<bool> {
        desk.asked();
        desk.goes_on("sleep 9", None)?;
        Ok(desk.asked().iter().any(|route| route == PostRoute::NAME))
    };
    assert!(is_posted(&desk)?);
    desk.went_through(Duration::ZERO)?;
    assert!(!desk.goes_on(LAST, None)?);
    assert_eq!(
        desk.asked().last().map(String::as_str),
        Some(EndedRoute::NAME)
    );
    assert!(!is_posted(&desk)?);

    let task: TaskId = "T-0001".parse()?;
    let held = Desk::open(Some(vec![Item::Learned { task }]))?;
    held.went_through(Duration::ZERO)?;
    assert!(held.goes_on(LAST, None)?);
    assert!(is_posted(&held)?);
    Ok(())
}

/// The unread message `M-0001`, whose text `landed` in a transcript.
fn unread(wake: Wake, landed: bool) -> Outcome<Item> {
    Ok(Item::Unread {
        id: "M-0001".parse()?,
        from: member_name("dev-2"),
        at: "2026-12-17T18:00:00+00:00".parse()?,
        wake,
        quiet: wake == Wake::Ride,
        landed: landed.then(|| "/work/transcript.jsonl".into()),
    })
}

/// The next conversation reads what comes from now on. Breaks: ask for `--last`; post a message to the conversation that is left, or
/// go on over one; or end the turn over a message that a call beside the take brought, or where the chat stays.
#[test]
fn a_take_that_moves_the_chat_ends_the_turn_by_itself() -> Outcome {
    for (take, landed, moves, ends) in [
        ("co take T-0001 Page", false, true, true),
        ("co pr take acme/shop#8", false, true, true),
        (
            r"cat > a <<'E'\nit\nE\nco take T-0001 Page",
            false,
            true,
            true,
        ),
        ("co take T-0001 Page", true, true, false),
        ("co take T-0001 Page", false, false, false),
    ] {
        let desk = Desk::open(Some(vec![unread(Wake::Now, landed)?]))?;
        if moves {
            desk.moves()?;
        }
        assert!(desk.goes_on(take, None)?, "{take}: it was refused");
        desk.asked();
        desk.went_through(Duration::ZERO)?;
        let case = format!("{take}, landed: {landed}, moves: {moves}");
        assert_eq!(desk.goes_on(take, None)?, !ends, "{case}");
        let asked = desk.asked();
        let posts = asked.iter().any(|route| route == PostRoute::NAME);
        assert!(!(ends && posts), "{case}: {asked:?}");
    }
    Ok(())
}

/// A prompt of the mod's can wait behind a turn that reads what it names. Breaks: begin a turn for it; or drop one that names a
/// message which is unread or an open ask, one beside which something new waits, one of a person's, or any where the daemon is
/// silent.
#[test]
fn a_prompt_whose_messages_are_read_begins_no_turn() -> Outcome {
    let of_mod = "1 company messages for you: M-0001 from dev-2. Their text is beside this prompt, or comes with your next tool call.";
    let of_other = of_mod.replace("M-0001", "M-0002");
    let of_person = format!("Why did I get this? {of_mod}");
    let of_both = format!("{of_mod} And what of the menu?");
    let ask = Item::Ask {
        id: "M-0001".parse()?,
        from: member_name("dev-2"),
        at: "2026-12-17T18:00:00+00:00".parse()?,
        review: None,
        left: Vec::new(),
    };
    for (open, prompt, begins) in [
        (Some(Vec::new()), of_mod, false),
        (Some(vec![unread(Wake::Ride, false)?]), &of_other, false),
        (Some(vec![unread(Wake::Ride, false)?]), of_mod, true),
        (Some(vec![unread(Wake::Now, false)?]), &of_other, true),
        (Some(vec![ask]), of_mod, true),
        (Some(Vec::new()), &of_person, true),
        (Some(Vec::new()), &of_both, true),
        (None, of_mod, true),
    ] {
        let case = format!("{open:?}: {prompt}");
        let said = Desk::open(open)?.prompted(prompt)?;
        assert_eq!(
            !said.contains(r#""decision":"block""#),
            begins,
            "{case}: {said}"
        );
    }
    Ok(())
}

/// The daemon tells the end of a workflow's run to the member whose call started it, and hears of the start here alone. Breaks:
/// ask nothing behind the last act, and nobody hears of the run's end; or leave room for a message, which nobody reads there.
#[test]
fn a_run_started_beside_the_last_act_is_told_without_room_for_a_message() -> Outcome {
    let desk = Desk::open(Some(Vec::new()))?;
    desk.went_through(Duration::ZERO)?;
    assert!(!desk.goes_on(LAST, None)?);

    // The last act asked for itself.
    desk.posts.lock().expect("the posts").clear();

    let conversation: Conversation = CONVERSATION.parse()?;
    Lines::of(&Home::at(desk.home.path())).note_start(&conversation)?;
    desk.goes_on("gh workflow run deploy.yml -R acme/shop", None)?;
    let mut posts = mem::take(&mut *desk.posts.lock().expect("the posts"));
    let [post] = posts.as_mut_slice() else {
        return Err(format!("not one ask: {posts:?}").into());
    };
    assert_eq!(post.runs, BTreeSet::from([RUN.parse()?]));
    assert!(!post.room.take("a"), "{:?}", post.room);
    Ok(())
}
