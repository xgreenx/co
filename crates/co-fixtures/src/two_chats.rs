//! Two chats of one role and what lies around them: one works on a row, the other reviews a request at its first version,
//! which has a second one by now, and a message lies at the action of each.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use crate::{
    github::{
        Repo as _,
        TRUNK,
    },
    staff::hired,
    tasks::commit_id,
};
use co_core::{
    Home,
    Sha,
};
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Change,
        Holds,
    },
};

/// The request that is reviewed.
pub const REQUEST: &str = "https://github.com/acme/shop/pull/7";
/// The file that it changes.
pub const FILE: &str = "menu.rs";
/// The role of both.
pub const ROLE: &str = "developer";
/// Who wrote to them, by session and name.
pub const LEAD: (&str, &str) = ("local_lead", "lead-1");
/// When each was given its action.
const GIVEN: &str = "2026-12-17T10:00:00+00:00";
/// When the last call of each was answered.
pub const CALLED: &str = "2026-12-17T12:00:00Z";

/// The part of the review that the second chat read: the whole text of the request at its first version.
pub const PART: &str = "The review of https://github.com/acme/shop/pull/7: about 40 tokens, all of them here.\n\
    menu.rs: `fn menu` prints the soup too.\n";
/// Its mark, the SHA-256 of it without the blanks at its end.
pub const MARK: &str = "4c4cf4a764cb539efbac40d3ee71eceae3e73fed25dcfb4a7273d9402bbdbeba";

/// A chat of the role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chat {
    /// Its member's name.
    pub name: &'static str,
    /// Its session.
    pub session: &'static str,
    /// The id of the conversation that it runs.
    pub conversation: &'static str,
    /// The key of the action that it was given.
    pub action: &'static str,
    /// How many tokens its last call read.
    pub tokens: u32,
    /// The command that it ran, and what that printed.
    pub ran: (&'static str, &'static str),
}

/// Works on a row. Its transcript holds a call of a tool with the result.
pub const WORKER: Chat = Chat {
    name: "dev-1",
    session: "local_a1",
    conversation: "7d0c1f9e-5b2a-4c3d-8e4f-000000000001",
    action: "developer/work/T-0001/Menu",
    tokens: 70_000,
    ran: ("co plan steps T-0001/Menu", "1. open: print the soup\n"),
};

/// Reviews [`REQUEST`]. Its transcript holds [`PART`].
pub const READER: Chat = Chat {
    name: "dev-2",
    session: "local_a2",
    conversation: "7d0c1f9e-5b2a-4c3d-8e4f-000000000002",
    action: "developer/review/acme/shop#7",
    tokens: 40_000,
    ran: ("co pr take https://github.com/acme/shop/pull/7", PART),
};

impl Chat {
    /// The action that it was given.
    pub fn action(&self) -> Action {
        self.action.parse().expect("the key of an action")
    }

    /// Its lines of the staff log, each with its end: its hire, and that it was given its action.
    pub fn staffed(&self) -> String {
        let holds = Change::Holds(Holds {
            at: GIVEN.parse().expect("a moment"),
            session: self.session.to_owned(),
            conversation: self.conversation.to_owned(),
            actions: vec![self.action()],
            begun: false,
            given: Vec::new(),
        });
        let holds = holds.line().expect("a line");
        let hired = hired("2026-12-17T09:00:00+00:00", self.session, self.name, ROLE);
        format!("{hired}\n{holds}\n")
    }

    /// The transcript of its conversation in `home`.
    pub fn transcript(&self, home: &Home) -> PathBuf {
        let name = format!("{}.jsonl", self.conversation);
        home.claude_projects().join("-dev").join(name)
    }

    /// Writes its transcript into `home`: what it was asked, a call of a tool, its result, and an answer; and which parts of a
    /// review it has whole.
    pub fn talk(&self, home: &Home) -> io::Result<()> {
        let (command, printed) = self.ran;
        let quoted = |text: &str| serde_json::to_string(text).expect("a string of JSON");
        let result = quoted(printed);
        let entry = |n: u32, kind: &str, message: String| {
            let before = match n {
                1 => "null".to_owned(),
                _ => quoted(&self.entry(n - 1)),
            };
            format!(
                r#"{{"type":"{kind}","uuid":"{}","parentUuid":{before},"sessionId":"{}","timestamp":"{CALLED}","isSidechain":false,"message":{message}}}"#,
                self.entry(n),
                self.conversation,
            ) + "\n"
        };
        let answer = |id: &str, block: String| {
            let tokens = self.tokens;
            format!(
                r#"{{"id":"{id}","role":"assistant","content":[{block}],"usage":{{"input_tokens":{tokens}}}}}"#
            )
        };
        let call = format!(
            r#"{{"type":"tool_use","id":"toolu_01","name":"Bash","input":{{"command":{}}}}}"#,
            quoted(command)
        );
        let lines = [
            entry(
                1,
                "user",
                r#"{"role":"user","content":"Go on with your piece."}"#.to_owned(),
            ),
            entry(2, "assistant", answer("msg_1", call)),
            entry(
                3,
                "user",
                format!(
                    r#"{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_01","content":{result}}}]}}"#
                ),
            ),
            entry(
                4,
                "assistant",
                answer("msg_2", r#"{"type":"text","text":"I have it."}"#.to_owned()),
            ),
        ];
        let path = self.transcript(home);
        fs::create_dir_all(path.parent().expect("its project's folder"))?;
        fs::write(&path, lines.concat())?;
        if *self != READER {
            return Ok(());
        }
        let seen = home.cache("co/seen");
        fs::create_dir_all(&seen)?;
        let path = quoted(&path.display().to_string());
        let part = format!(r#"{{"mark":"{MARK}","transcript":{path},"length":0}}"#);
        fs::write(seen.join(self.conversation), part + "\n")
    }

    /// The id of the entry `n` of its transcript.
    fn entry(&self, n: u32) -> String {
        let last = self.conversation.len() - 1;
        format!(
            "{n:08x}-0000-4000-8000-00000000000{}",
            &self.conversation[last..]
        )
    }
}

/// The staff log of both.
pub fn staff_log() -> String {
    WORKER.staffed() + &READER.staffed()
}

/// The versions of [`REQUEST`] in a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    /// The commit that it begins at.
    pub base: Sha,
    /// The first version, which the reader has.
    pub first: Sha,
    /// The second one, which nobody has read.
    pub second: Sha,
}

impl Versions {
    /// Commits them on the branch `soup` of a new repository in the folder at `path`, whose [`TRUNK`] is their base.
    pub fn commit(path: &Path) -> io::Result<Versions> {
        path.init(TRUNK);
        let commits = |lines: &[&str], subject: &str| -> io::Result<Sha> {
            let body: String = lines
                .iter()
                .map(|line| format!("    {line}();\n"))
                .collect();
            fs::write(path.join(FILE), format!("fn menu() {{\n{body}}}\n"))?;
            Ok(commit_id(&path.commit_all(subject)))
        };
        let base = commits(&["bread"], "Print the bread")?;
        path.run(&["checkout", "-q", "-b", "soup"]);
        let first = commits(&["bread", "soup"], "Print the soup")?;
        let second = commits(&["bread", "soup", "tea"], "Print the tea")?;
        Ok(Versions {
            base,
            first,
            second,
        })
    }

    /// What the reader's kept look at the first version holds, as the file beside its review's form does.
    pub fn kept(&self) -> String {
        let (head, base, conversation) = (&self.first, &self.base, READER.conversation);
        format!(
            r#"{{"conversation":"{conversation}","before":null,"last":{{"head":"{head}","base":"{base}","known":{{
                "lines":{{"{FILE}":[[1,5]]}},"added":{{"{FILE}":[[3,4]]}},"removed":{{}},"pieces":[],"told":[],
                "placed":{{}},"changed":["{FILE}"]}},"parts":[["{MARK}"]]}}}}"#
        )
    }
}

/// An ask of [`LEAD`] at the worker's action, which the worker read and did not answer.
pub const READ: &str = "M-0001";
/// An ask of [`LEAD`] at the reader's action, which nobody read.
pub const UNREAD: &str = "M-0002";

/// The messages log with both.
pub fn mail() -> String {
    let (session, name) = LEAD;
    let sent = |id: &str, action: &str, text: &str| {
        format!(
            r#"{{"v":1,"kind":"sent","id":"{id}","at":"2026-12-17T10:30:00+00:00","sender":"{session}","name":"{name}","to":["{action}"],"address":"{action}","text":"{text}"}}"#
        ) + "\n"
    };
    let reader = WORKER.session;
    let read = format!(
        r#"{{"v":1,"kind":"read","id":"{READ}","reader":"{reader}","at":"2026-12-17T10:31:00+00:00"}}"#
    );
    [
        sent(READ, WORKER.action, "Which soup?"),
        sent(UNREAD, READER.action, "Does the tea belong here?"),
        read + "\n",
    ]
    .concat()
}
