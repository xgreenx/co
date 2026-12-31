//! Files beside messages: which are asked for, with whose token, and who gets them.

use co_core::ChatMessage;
use co_reader::{
    Ask,
    Earlier,
    FileContent,
    GivenFile,
    LeftOut,
};
use co_slack::{
    ChatStep,
    Heard,
};

use crate::{
    made_up::{
        MadeUp,
        Reply,
    },
    office::{
        Did,
        Office,
        Post,
        REPLIES,
        UNREADABLE,
        at,
        heard,
        slack,
    },
};

/// The head of a PNG of 800 by 600 pixels.
const PICTURE: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x03\x20\0\0\x02\x58\x08\x02\0\0\0";
/// The same of 30,000 by 30,000 pixels.
const HUGE: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x75\x30\0\0\x75\x30\x08\x02\0\0\0";
const WARNING: &str = "Don't send keys or passwords, also not in a picture.";

/// The first message of a thread, by `user`, with files as `files` lists them.
fn thread(user: &str, files: &str) -> Reply {
    let text = format!(
        r#"{{"ok":true,"messages":[{{"type":"message","user":"{user}","text":"See","ts":"1760000000.000100","files":[{files}]}}]}}"#
    );
    Reply(200, "", text.leak())
}

/// A file as Slack lists it, at `address`.
fn listed(address: &str, size: usize) -> String {
    format!(
        r#"{{"id":"F1","name":"<!channel> evil.example @/etc/hosts","mimetype":"image/png","mode":"hosted","is_external":false,"size":{size},"url_private":"{address}"}}"#
    )
}

/// One at `path` where Slack keeps its files.
fn kept(path: &str, bytes: &[u8]) -> String {
    listed(&format!("https://files.slack.com/{path}"), bytes.len())
}

/// A message that says `words`, the first of its thread.
fn first(words: &str) -> Heard {
    heard("U0ADA", words, 0)
}

/// What came of a message.
struct Came {
    said: Vec<String>,
    /// The paths that were asked for, each with the token it was asked with.
    asked: Vec<(String, String)>,
    office: Office,
}

impl Came {
    /// Of `heard`, which Slack lists as `reply` says.
    fn of(slack: MadeUp, office: Office, heard: &Heard) -> Came {
        let attendant = slack.attendant(&office);
        attendant.book().take(heard, at(10)).expect("taken");
        attendant.settle(heard, at(10)).expect("settled");
        drop(attendant);
        let mut came = Came {
            said: Vec::new(),
            asked: Vec::new(),
            office,
        };
        for call in slack.calls() {
            if call.line == "POST /api/chat.postMessage" {
                let post: Post = serde_json::from_str(&call.body).expect("a post");
                came.said.push(post.text);
            } else if let Some((_, path)) = call.line.split_once("/files/") {
                came.asked.push((path.to_owned(), call.bearer));
            }
        }
        came
    }

    /// What there is of the one file of the one question.
    fn read(&self) -> FileContent {
        let read = self.office.read();
        let [files] = &read[..] else {
            panic!("{read:?}")
        };
        let [file] = &files[..] else {
            panic!("{files:?}")
        };
        file.content.clone()
    }

    /// The files that went to the team.
    fn handed(&self) -> Vec<GivenFile> {
        let did = self.office.did();
        let files = did.iter().find_map(|did| match did {
            Did::Handed(task) => Some(task.files.clone()),
            Did::Asked(question) => Some(question.files.clone()),
            Did::Sorted { .. } | Did::Replied | Did::Cancelled(..) => None,
        });
        files.expect("nothing went to the team")
    }

    /// Whether the team hears that the question stands behind `message`: by its name it lets go of a forgotten talk.
    fn names_to_the_team(&self, message: &ChatMessage) -> bool {
        self.office.did().iter().any(|did| match did {
            Did::Asked(question) => question.context.after.contains(message),
            _ => false,
        })
    }
}

/// Break: name the file as its sender did, and Slack makes a link and a call to everybody of it.
#[test]
fn a_picture_goes_to_the_model_and_is_told_by_its_number_alone() {
    let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("T0-F1/a.png", PICTURE))])])
        .holding("T0-F1/a.png", PICTURE);
    let office = Office::that_reads(Ask::Question);
    let came = Came::of(slack, office, &first("What is this?"));
    assert_eq!(came.read(), FileContent::Read(PICTURE.to_vec().into()));
    let asked = ("T0-F1/a.png".to_owned(), "Bearer xoxb-made-up".to_owned());
    assert_eq!(came.asked, [asked]);
    let [said] = &came.said[..] else {
        panic!("{:?}", came.said)
    };
    let told = format!("I read file 1, a picture. {WARNING}");
    assert!(
        said.starts_with("At six.") && said.ends_with(&told),
        "{said}"
    );
    assert!(
        !said.contains("channel") && !said.contains("evil"),
        "{said}"
    );
}

/// Breaks: compare the start of the host; leave the user name or the port in; take any address that Slack names.
#[test]
fn the_token_goes_to_no_other_address() {
    for address in [
        "https://files.slack.com@evil.example/a.png",
        "https://files.slack.com:8443/a.png",
        "https://me@files.slack.com/a.png",
        "https://evil-files.slack.com/a.png",
        "https://evil.example/https://files.slack.com/a.png",
        "https://files.slack.com.evil.example/a.png",
        "http://files.slack.com/a.png",
        "https://files.slack.com/a.png\\u0000",
        "https://files.slack.com/{a,b}.png",
        "https://files.slack.com/a.png#b",
        "",
    ] {
        let listed = listed(address, PICTURE.len());
        let slack = slack(&[(REPLIES, &[thread("U0ADA", &listed)])]);
        let office = Office::that_reads(Ask::Question);
        let came = Came::of(slack, office, &first("What is this?"));
        assert_eq!(
            came.read(),
            FileContent::Left(LeftOut::Unloaded),
            "{address}"
        );
        assert_eq!(came.asked, [], "{address}");
    }
}

/// Break: follow where the answer points, and the token goes there.
#[test]
fn a_redirect_is_followed_nowhere() {
    let other = MadeUp::with(&[]).holding("stolen", PICTURE);
    let header = format!(
        "Location: http://127.0.0.1:{}/files/stolen\r\n",
        other.port()
    );
    let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("a.png", PICTURE))])])
        .answering("a.png", (302, header), b"");
    let office = Office::that_reads(Ask::Question);
    let came = Came::of(slack, office, &first("What is this?"));
    assert_eq!(came.read(), FileContent::Left(LeftOut::Unloaded));
    assert_eq!(other.calls(), []);
}

/// Breaks: read a page that asks for a sign-in as a text; keep the first bytes of a file longer than Slack says.
#[test]
fn a_file_of_another_size_than_slack_says_is_not_read() {
    for bytes in [&b"<html>Sign in</html>"[..], &PICTURE.repeat(9000)] {
        let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("a.png", PICTURE))])])
            .holding("a.png", bytes);
        let office = Office::that_reads(Ask::Question);
        let came = Came::of(slack, office, &first("What is this?"));
        assert_eq!(came.read(), FileContent::Left(LeftOut::Unloaded));
    }
}

/// Break: go by the name or by Slack's word for what a file is.
#[test]
fn what_no_session_may_read_is_left_out_with_its_reason() {
    let secret = format!("token = ghp_{}", "a1".repeat(18));
    for (bytes, why) in [
        (HUGE, LeftOut::Large),
        (b"PK\x03\x04 and more", LeftOut::Kind),
        (b"%PDF-1.7 <</Encrypt 5 0 R>>", LeftOut::Locked),
        (secret.as_bytes(), LeftOut::Credential),
    ] {
        let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("a.png", bytes))])])
            .holding("a.png", bytes);
        let office = Office::that_reads(Ask::Question);
        let came = Came::of(slack, office, &first("What is this?"));
        assert_eq!(came.read(), FileContent::Left(why));
    }
}

/// Break: load each file that a message names, however many there are.
#[test]
fn four_files_are_read_and_each_other_is_named() {
    let files: Vec<String> = (0..6).map(|_| kept("a.png", PICTURE)).collect();
    let slack = slack(&[(REPLIES, &[thread("U0ADA", &files.join(","))])])
        .holding("a.png", PICTURE);
    let office = Office::that_reads(Ask::Question);
    let came = Came::of(slack, office, &first("What is this?"));
    assert_eq!(came.asked.len(), 4);
    let left = "I left out file 5: four are read at most. I left out file 6: four are read at most.";
    assert!(came.said[0].contains(left), "{:?}", came.said);
}

/// Break: answer that the message is empty.
#[test]
fn files_without_words_are_a_question() {
    let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("a.png", PICTURE))])])
        .holding("a.png", PICTURE);
    let office = Office::that_reads(Ask::Task);
    let came = Came::of(slack, office, &first(""));
    assert_eq!(came.office.did(), [Did::Replied]);
    assert!(came.said[0].starts_with("At six."), "{:?}", came.said);
}

/// Breaks: hand the picture over before anybody looked at it; or say that it went along.
#[test]
fn a_picture_with_a_credential_goes_to_no_task() {
    let files = [kept("a.png", PICTURE), kept("b.png", PICTURE)].join(",");
    let slack = slack(&[(REPLIES, &[thread("U0ADA", &files)])])
        .holding("a.png", PICTURE)
        .holding("b.png", PICTURE);
    let mut office = Office::that_reads(Ask::Task);
    office.credentials = vec![2];
    let came = Came::of(slack, office, &first("Task: mend this"));
    let contents: Vec<FileContent> =
        came.handed().into_iter().map(|file| file.content).collect();
    let read = FileContent::Read(PICTURE.to_vec().into());
    assert_eq!(contents, [read, FileContent::Left(LeftOut::Credential)]);
    let said = &came.said[0];
    assert!(said.starts_with("Taken as a task."), "{said}");
    assert!(said.contains("I read file 1, a picture."), "{said}");
    assert!(
        said.contains("File 2 seems to show a credential, so I left it out."),
        "{said}"
    );
}

/// Break: weigh the files of an answer alone, or of what goes to the team, and a model reads a heavy one in the other.
#[test]
fn a_file_that_costs_too_much_is_given_to_nobody() {
    let left = FileContent::Left(LeftOut::Heavy);
    for (ask, words) in [(Ask::Question, "Why?"), (Ask::Task, "Task: mend this")] {
        let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("a.png", PICTURE))])])
            .holding("a.png", PICTURE);
        let mut office = Office::that_reads(ask);
        office.heavy = vec![1];
        let came = Came::of(slack, office, &first(words));
        let content = match ask {
            Ask::Question => came.read(),
            _ => came.handed().remove(0).content,
        };
        assert_eq!(content, left, "{words}");
        let told = "I left out file 1: it holds too much";
        assert!(came.said[0].contains(told), "{:?}", came.said);
    }
}

/// What came of Ada's question with a heavy file and `others`, which no source answers.
fn heavy_and(others: &[&str], needs: &[u32]) -> Came {
    let names = ["heavy.png"].into_iter().chain(others.iter().copied());
    let files: Vec<String> = names.map(|name| kept(name, PICTURE)).collect();
    let slack = slack(&[(REPLIES, &[thread("U0ADA", &files.join(","))])])
        .holding("heavy.png", PICTURE)
        .holding("b.png", PICTURE);
    let mut office = Office::that_reads(Ask::Question);
    office.knows = false;
    office.needs = needs.to_vec();
    office.heavy = vec![1];
    Came::of(slack, office, &first("What does it say?"))
}

/// Break: ask the team, which gets no such file either.
#[test]
fn a_question_about_a_heavy_file_alone_is_asked_of_nobody() {
    let came = heavy_and(&[], &[1]);
    assert_eq!(came.office.did().last(), Some(&Did::Replied));
    let [said] = &came.said[..] else {
        panic!("{:?}", came.said)
    };
    let told =
        "I can't answer that without the file. I left out file 1: it holds too much";
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said.starts_with(told), "{said}");
    assert!(!said.contains("team"), "{said}");
}

/// Break: go by the heavy file alone, and a question about the one that was read reaches nobody.
#[test]
fn a_question_with_a_heavy_file_and_one_that_was_read_goes_to_the_team() {
    let came = heavy_and(&["b.png"], &[1]);
    let read = FileContent::Read(PICTURE.to_vec().into());
    assert_eq!(came.handed()[1].content, read);
    assert!(came.said[0].contains("I asked the team"), "{:?}", came.said);
}

/// Break: turn away each question that came with a heavy file.
#[test]
fn a_question_that_stands_without_its_heavy_file_goes_to_the_team() {
    let came = heavy_and(&[], &[]);
    assert_eq!(came.handed()[0].content, FileContent::Left(LeftOut::Heavy));
    assert!(came.said[0].contains("I asked the team"), "{:?}", came.said);
}

/// Break: send every file of the thread to the team, and somebody without a right there writes to it.
#[test]
fn somebody_else_s_file_helps_an_answer_and_never_reaches_the_team() {
    let theirs = thread("U0CAT", &kept("cat.png", PICTURE));
    let slack = slack(&[(REPLIES, &[theirs])]).holding("cat.png", PICTURE);
    let mut office = Office::that_reads(Ask::Question);
    office.knows = false;
    let question = Heard {
        thread: first("").time,
        ..heard("U0ADA", "What is this?", 9)
    };
    let came = Came::of(slack, office, &question);
    assert_eq!(came.read(), FileContent::Read(PICTURE.to_vec().into()));
    assert_eq!(came.handed(), []);
}

/// Ada's first message with a picture, and what somebody said after it.
fn talk() -> MadeUp {
    let picture = kept("a.png", PICTURE);
    let text = format!(
        r#"{{"ok":true,"messages":[
            {{"type":"message","user":"U0ADA","text":"See","ts":"1760000000.000100","files":[{picture}]}},
            {{"type":"message","user":"U0CAT","text":"A nice door","ts":"1760000005.000100"}}
        ]}}"#
    );
    slack(&[(REPLIES, &[Reply(200, "", text.leak())])]).holding("a.png", PICTURE)
}

/// Ada's question in the thread of [`talk`].
fn later() -> Heard {
    Heard {
        thread: first("").time,
        ..heard("U0ADA", "What is this?", 9)
    }
}

/// What was said after it may repeat it. Breaks: give the model all that Slack shows; go by the record or by the team alone;
/// look only for a message that Slack still shows; leave out the words and load the files; or keep the forgotten message's
/// name from the team.
#[test]
fn nothing_said_since_a_forgotten_message_reaches_a_model() {
    enum Forgot {
        Nobody,
        Record,
        Team,
        /// The team, a reply that Slack shows no more.
        Deleted,
    }
    let said = |by: &str, text: &str| Earlier {
        by: by.to_owned(),
        text: text.to_owned(),
    };
    let all = vec![said("Ada", "See"), said("somebody", "A nice door")];
    for (forgot, thread, files) in [
        (Forgot::Nobody, all, 1),
        (Forgot::Record, Vec::new(), 0),
        (Forgot::Team, Vec::new(), 0),
        (Forgot::Deleted, Vec::new(), 0),
    ] {
        let (slack, mut office) = (talk(), Office::that_reads(Ask::Question));
        office.knows = false;
        let first = first("See").message();
        match forgot {
            Forgot::Nobody => {}
            Forgot::Record => {
                let attendant = slack.attendant(&office);
                let forgets = attendant.book().forget(&first, at(1));
                forgets.expect("forgotten");
            }
            Forgot::Team => office.forgotten.push(first.clone()),
            Forgot::Deleted => office.forgotten.push(heard("U0ADA", "", 3).message()),
        }
        let came = Came::of(slack, office, &later());
        assert_eq!(came.office.threads(), [thread]);
        assert_eq!(came.asked.len(), files);
        assert_eq!(came.handed().len(), files);
        assert!(came.names_to_the_team(&first));
    }
}

/// A death while the team takes the question. Break: look for forgotten messages in the way of a new question alone.
#[test]
fn a_question_on_its_way_to_the_team_loads_no_forgotten_file() {
    let (slack, mut office) = (talk(), Office::that_reads(Ask::Question));
    office.forgotten.push(first("See").message());
    let question = later();
    let attendant = slack.attendant(&office);
    attendant.book().take(&question, at(10)).expect("taken");
    let passed = attendant
        .book()
        .step(&question.message(), ChatStep::Passed, at(10));
    passed.expect("a step");
    drop(attendant);
    let came = Came::of(slack, office, &question);
    assert_eq!(came.handed(), []);
    assert_eq!(came.asked, []);
    assert!(came.names_to_the_team(&first("See").message()));
}

/// Break: lose the task with its files where the application may not read the place.
#[test]
fn a_task_goes_on_without_files_that_slack_does_not_show() {
    let slack = slack(&[(REPLIES, &[UNREADABLE])]);
    let task = Heard {
        files: true,
        ..first("Task: mend this")
    };
    let came = Came::of(slack, Office::that_reads(Ask::Task), &task);
    assert_eq!(came.handed(), []);
    let line = "Taken as a task, without its files: I can't read them here.";
    assert_eq!(came.said, [line]);
}

/// Break: load the files and have them looked through at each new try, and a store without room costs a session each time.
#[test]
fn files_are_loaded_and_looked_through_once_for_all_tries() {
    let file = FileContent::Read(PICTURE.to_vec().into());
    for (ask, words) in [(Ask::Task, "Task: mend this"), (Ask::Question, "Why?")] {
        let slack = slack(&[(REPLIES, &[thread("U0ADA", &kept("a.png", PICTURE))])])
            .holding("a.png", PICTURE);
        let mut office = Office::that_reads(ask);
        office.knows = false;
        office.credentials = vec![2];
        *office.full.get_mut().expect("the count") = 3;
        let heard = first(words);
        let attendant = slack.attendant(&office);
        attendant.book().take(&heard, at(10)).expect("taken");
        for _ in 0..3 {
            assert!(attendant.settle(&heard, at(10)).is_err());
        }
        // The files that were asked for since it was asked last.
        let loads = || {
            let calls = slack.calls().into_iter();
            calls.filter(|call| call.line.contains("/files/")).count()
        };
        assert_eq!(loads(), 1);
        attendant.settle(&heard, at(10)).expect("settled");
        assert_eq!((office.looks(), loads()), (1, 0));
        drop(attendant);
        let handed = office.did().into_iter().find_map(|did| match did {
            Did::Handed(task) => Some(task.files),
            Did::Asked(question) => Some(question.files),
            _ => None,
        });
        assert_eq!(handed.expect("handed")[0].content, file);
    }
}
