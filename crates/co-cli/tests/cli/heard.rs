//! `cmd::hook::heard`: which steps of a session a note's event hears, and how often one happened lately.

use std::{
    error::Error,
    fs,
    path::Path,
};

use co_cli::cmd::hook::{
    call::ToolCall,
    heard::{
        Firings,
        Heard,
        Step,
        Transcripts,
    },
    workplace::{
        Shown as By,
        Workplace,
    },
};
use co_core::{
    Home,
    PullRequestRef,
};
use co_ledger::notes::{
    AnyOf,
    Event,
    On,
    Shown,
};
use serde::Serialize;

type Outcome = Result<(), Box<dyn Error>>;

/// A Bash call and its answer, as Claude Code's hooks give it.
fn ran(command: &str, stdout: &str) -> ToolCall {
    let mut call = ToolCall {
        tool_name: "Bash".to_owned(),
        ..ToolCall::default()
    };
    call.tool_input.command = Some(command.to_owned());
    call.tool_response.get_or_insert_default().stdout = Some(stdout.to_owned());
    call
}

/// The event `on` with the words `has`.
///
/// A ` | ` in a word parts its forms.
fn event(on: On, has: &[&str]) -> Event {
    let forms = |word: &&str| {
        let forms: Vec<String> = word.split(" | ").map(str::to_owned).collect();
        AnyOf::try_from(forms).expect("a form")
    };
    Event {
        on,
        has: has.iter().map(forms).collect(),
        lacks: Vec::new(),
        command: Vec::new(),
        seen: Shown::Unshown {
            why: "made here".to_owned(),
        },
    }
}

/// The words count where they stand together on a line of the command, and not in a text it carries or in a call that
/// speaks of others through `co`. Breaks: hear a call that speaks, by its variable too; hear words of two lines; split a
/// line that goes on in the next; hear the pattern of a search, a message or a text that is written; or miss what a shell
/// reads.
#[test]
fn a_call_hears_the_words_of_one_line() {
    let push = event(On::Call, &["git push", "--force"]);
    for command in [
        "git push --force origin main",
        "cd /w && GIT_TRACE=1 git  PUSH origin --force",
        "bash -lc 'git push --force'",
        "nice git push --force 2>&1 | tail -3",
        "git push origin \\\n  main --force",
        "bash -s <<'EOF'\ngit push --force\nEOF",
        "docker run -i alpine sh <<'EOF'\ngit push --force\nEOF",
        "rg push docs && git push --force",
        "echo \"$(git push --force)\" > out",
        "git commit -m \"$(git push --force)\"",
    ] {
        assert!(Heard::call(&ran(command, "")).fires(&push), "{command}");
    }
    for command in [
        "git push origin main",
        "git push origin main\nrm --force x",
        "git pushd --force",
        "co recall git push --force",
        "/w/bin/co-current recall 'may I git push --force?' | head -5",
        "co msg send dry-peer 'I ran git push --force'",
        "co memory propose git push --force",
        "bash -c 'co decision add git push --force'",
        "C=/w/bin/co; $C recall git push --force",
        "co note recheck N-0001 --because 'git push --force'",
        "rg 'git push --force' docs",
        "git log | grep -E 'git push --force'",
        "git grep 'git push --force' main -- docs",
        "git commit -m 'no git push --force'",
        "git log --grep='git push --force'",
        "gh pr comment 1 --body=\"git push --force\"",
        "bash -s <<'EOF'\ngit commit -m 'git push --force'\nEOF",
        "echo 'git push --force' >> note.md",
        "cat > note.md <<'EOF'\ngit push --force\nEOF",
        "python3 - <<'EOF'\nprint('git push --force')\nEOF",
    ] {
        assert!(!Heard::call(&ran(command, "")).fires(&push), "{command}");
    }
    for (command, words) in [
        ("sed -i '' 's/a/b/' /w/app.toml", ["sed -i", "app.toml"]),
        ("git grep -O push docs/flow", ["git grep", "docs/flow"]),
        (
            "psql shop <<'EOF'\nEXPLAIN ANALYZE SELECT 1\nEOF",
            ["psql", "shop"],
        ),
        (
            "psql shop <<'EOF'\nEXPLAIN ANALYZE SELECT 1\nEOF",
            ["explain analyze", "select 1"],
        ),
    ] {
        let heard = Heard::call(&ran(command, ""));
        assert!(heard.fires(&event(On::Call, &words)), "{command}");
    }
    let mut unsent = event(On::Answer, &["no member"]);
    unsent.command = event(On::Call, &["co msg send"]).has;
    let mut refused = ran("co msg send dry-peer hello", "");
    refused.tool_response = None;
    refused.error = Some("the hook refused it: no member dry-peer".to_owned());
    assert!(
        Heard::call(&refused).fires(&unsent),
        "a refusal is an event"
    );
    let mut looped = event(On::Call, &["for ", " in $"]);
    looped.lacks = vec!["bash -c".to_owned(), "in $(".to_owned()];
    for (command, fires) in [
        ("for f in $F; do wc -l $f; done", true),
        ("bash -c 'for f in $F; do wc -l $f; done'", false),
        ("for f in $(ls); do wc -l $f; done", false),
    ] {
        assert_eq!(
            Heard::call(&ran(command, "")).fires(&looped),
            fires,
            "{command}"
        );
    }
    assert!(
        !Heard::call(&ran("curl --timeout 5 x", ""))
            .fires(&event(On::Call, &["timeout"])),
        "an option is no word"
    );
    let mut read = ToolCall {
        tool_name: "Read".to_owned(),
        ..ToolCall::default()
    };
    read.tool_input.file_path = Some("/w/SETUP.md".to_owned());
    assert!(Heard::call(&read).fires(&event(On::Call, &["read", "setup.md"])));
}

/// An event that did not happen says why, for the member whose note quotes the step. Break: answer any reason for all.
#[test]
fn a_missed_event_says_why() {
    let push = event(On::Call, &["git push | git pull", "origin"]);
    let mut without = push.clone();
    without.lacks = vec!["--dry-run".to_owned()];
    let mut refused = event(On::Answer, &["rejected"]);
    refused.command = push.has.clone();
    for (event, command, text, said) in [
        (&push, "git push origin", "", None),
        (
            &push,
            "git fetch origin",
            "",
            Some("`git push` or `git pull` is not there"),
        ),
        (
            &push,
            "git push my-origin",
            "",
            Some("`origin` stands there only inside a longer word"),
        ),
        (
            &push,
            "git push\nls origin",
            "",
            Some("its words do not stand there together"),
        ),
        (
            &without,
            "git push --dry-run origin",
            "",
            Some("`--dry-run`, which the event `lacks`, is there"),
        ),
        (&refused, "git push origin", "rejected", None),
        (
            &refused,
            "git fetch origin",
            "rejected",
            Some("another command than the event's was answered"),
        ),
        (
            &refused,
            "co msg show 7 # git push",
            "rejected",
            Some(
                "the call speaks of other calls or ran no command, so what it showed is no event; quote the answer of a call that did something",
            ),
        ),
        (
            &event(On::Message, &["origin"]),
            "git push origin",
            "",
            Some("the step holds no message"),
        ),
    ] {
        let missed = Heard::call(&ran(command, text)).missed(event);
        assert_eq!(
            missed.map(|why| why.to_string()).as_deref(),
            said,
            "{command}"
        );
    }
}

/// An answer counts with the words of the command that gave it and without the words it must not hold, a failed call's
/// too; what a call that speaks prints is no answer. Breaks: hear what `co msg`
/// prints; take a path or a pattern that holds the command for the command; miss one that runs inside quotes; or read those
/// without an end.
#[test]
fn an_answer_is_heard_with_the_words_of_its_command() {
    let mut refused = event(On::Answer, &["[remote rejected]", "workflow"]);
    refused.command = event(On::Call, &["git pull | git push"]).has;
    refused.lacks = vec!["dry run".to_owned()];
    let text = "! [remote  rejected]\n main (refusing to update Workflow x)";
    assert!(Heard::call(&ran("git push 2>&1 | tail -3", text)).fires(&refused));
    for command in [
        "echo \"$(git push 2>&1)\"",
        "echo $(echo \"`git push`\")",
        "bash -s <<'EOF'\ngit push\nEOF",
        "ssh box <<'EOF'\ngit push\nEOF",
    ] {
        assert!(
            Heard::call(&ran(command, text)).fires(&refused),
            "{command}"
        );
    }
    // Read without a bound, the last one takes minutes or the whole stack.
    for deep in [5, 3_000] {
        let command = [
            "echo \"$(".repeat(deep),
            "git push".to_owned(),
            ")\"".repeat(deep),
        ];
        let heard = Heard::call(&ran(&command.concat(), text));
        assert!(heard.fires(&refused), "{deep} inside one another");
    }
    let mut failed = ran("git push", "");
    failed.tool_response = None;
    failed.error = Some(format!("Exit code 1\n{text}"));
    assert!(Heard::call(&failed).fires(&refused), "a failed call");
    for (command, text) in [
        ("git push", format!("{text} (dry run)")),
        ("git fetch", text.to_owned()),
        ("co msg show 7 # git push", text.to_owned()),
        ("C=/w/bin/co; git push; $C recall push", text.to_owned()),
        ("tail '/w/git push/log'", text.to_owned()),
        ("echo '$(git push)'", text.to_owned()),
        ("grep 'git push' log", text.to_owned()),
    ] {
        assert!(
            !Heard::call(&ran(command, &text)).fires(&refused),
            "{command}"
        );
    }
}

/// A file counts as written by a tool that writes, by its path; a file only read does not.
/// Break: hear every path a call names.
#[test]
fn a_written_file_is_heard_by_its_path() {
    let migration = event(On::Written, &["migrations/", ".sql | .psql"]);
    let new = event(On::Created, &["migrations/"]);
    let mut call = ToolCall {
        tool_name: "Edit".to_owned(),
        ..ToolCall::default()
    };
    call.tool_input.file_path = Some("/w/migrations/0003_add.sql".to_owned());
    assert!(Heard::call(&call).fires(&migration));
    assert!(!Heard::call(&call).fires(&new), "a file that was there");
    call.tool_name = "Write".to_owned();
    call.tool_response.get_or_insert_default().kind = Some("create".to_owned());
    assert!(
        Heard::call(&call).fires(&new),
        "a new file, as a hook tells it"
    );
    call.tool_response.get_or_insert_default().kind = None;
    call.tool_response.get_or_insert_default().stdout =
        Some("File created successfully at: /w/x".to_owned());
    assert!(
        Heard::call(&call).fires(&new),
        "a new file, as a transcript tells it"
    );
    call.tool_name = "Read".to_owned();
    assert!(!Heard::call(&call).fires(&migration), "a file read");
}

/// A message is heard over its lines, quoted or not. Break: compare its text as it came.
#[test]
fn a_message_is_heard_over_its_quoted_lines() {
    let told = Heard::message(
        "M-12 from lead-2 to dev-1 (dev-1) at 2026-12-22T14:00:00+00:00\n> please merge\n> main in",
    );
    assert!(told.fires(&event(On::Message, &["from lead-2", "merge main in"])));
    assert!(!told.fires(&event(On::Call, &["merge main in"])));
    assert!(!told.fires(&event(On::Message, &[])), "no word is no event");
}

/// A transcript's entry, the fields the replay reads.
#[derive(Serialize)]
struct Entry<'t> {
    #[serde(rename = "type")]
    kind: &'t str,
    uuid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<Message<'t>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<Attachment<'t>>,
}

/// An entry's message.
#[derive(Serialize)]
struct Message<'t> {
    content: Vec<Block<'t>>,
}

/// A message's block.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block<'t> {
    ToolUse {
        id: String,
        name: &'t str,
        input: Input<'t>,
    },
    ToolResult {
        tool_use_id: String,
        content: &'t str,
    },
}

/// What a Bash call is given.
#[derive(Serialize)]
struct Input<'t> {
    command: &'t str,
}

/// What a hook adds beside a prompt.
#[derive(Serialize)]
struct Attachment<'t> {
    #[serde(rename = "type")]
    kind: &'t str,
    content: Vec<&'t str>,
}

/// The transcript of the calls `calls`, each a command and its answer, and of a hook's text `told`.
fn transcript(calls: &[(&str, &str)], told: &str) -> Result<String, serde_json::Error> {
    let said = |kind, uuid, block| Entry {
        kind,
        uuid,
        message: Some(Message {
            content: vec![block],
        }),
        attachment: None,
    };
    let mut entries = Vec::new();
    for (n, &(command, content)) in calls.iter().enumerate() {
        let id = format!("call-{n}");
        let (name, input) = ("Bash", Input { command });
        entries.push(said(
            "assistant",
            format!("asked-{n}"),
            Block::ToolUse {
                id: id.clone(),
                name,
                input,
            },
        ));
        entries.push(said(
            "user",
            format!("answered-{n}"),
            Block::ToolResult {
                tool_use_id: id,
                content,
            },
        ));
    }
    entries.push(Entry {
        kind: "attachment",
        uuid: "told".to_owned(),
        message: None,
        attachment: Some(Attachment {
            kind: "hook_additional_context",
            content: vec![told],
        }),
    });
    entries
        .iter()
        .map(|entry| Ok(serde_json::to_string(entry)? + "\n"))
        .collect()
}

/// An event's count comes with the calls looked at, the sessions it happened in and at most five places, each with the
/// entry it stands in, and none from a session that is no member's or from a day long past in one still written to. Break: read every
/// transcript in the folder, or date a place by its transcript's last write.
#[test]
fn an_event_is_counted_over_the_recent_transcripts() -> Outcome {
    let projects = tempfile::tempdir()?;
    let project = projects.path().join("-w");
    fs::create_dir(&project)?;
    let header = "M-000007 from lead-2 to dev-1 (dev-1) at 2026-12-22T14:00:00+00:00";
    let told = format!(
        "Company messages for you.\n\n{header}\n> a quiet lane\n\nM-000008 from x to y (y) at z\n> no"
    );
    let pushes = vec![("git push", "rejected"); 7];
    fs::write(project.join("one.jsonl"), transcript(&pushes, &told)?)?;
    fs::write(
        project.join("two.jsonl"),
        transcript(&[("ls", "rejected"), ("git push", "ok")], "no message")?,
    )?;
    fs::write(project.join("owners.jsonl"), transcript(&pushes, &told)?)?;
    let old: String = transcript(&pushes, &told)?
        .lines()
        .map(|line| {
            line.replacen('{', r#"{"timestamp":"2026-01-01T00:00:00Z","#, 1) + "\n"
        })
        .collect();
    fs::write(project.join("old.jsonl"), old)?;
    let transcripts = Transcripts {
        projects: projects.path().to_owned(),
        members: ["one", "two", "old"].map(str::to_owned).into(),
    };
    let fired = Firings::of(&event(On::Answer, &["rejected"]), &transcripts)?;
    assert_eq!((fired.steps, fired.count, fired.sessions), (9, 8, 2));
    assert!((1..=5).contains(&fired.places.len()), "{:?}", fired.places);
    assert_eq!(fired.places[0].entry, "answered-0");
    let told = Firings::of(
        &event(On::Message, &["from lead-2", "quiet lane"]),
        &transcripts,
    )?;
    assert_eq!((told.count, told.places[0].entry.as_str()), (1, "told"));
    let mut steps = Vec::new();
    Step::each(&project.join("two.jsonl"), |step| {
        steps.push((step.entry, step.line, step.said))
    })?;
    let said = |words: [&str; 2]| words.map(str::to_owned).to_vec();
    let answered = [
        ("answered-0", 2, said(["ls", "rejected"])),
        ("answered-1", 4, said(["git push", "ok"])),
    ];
    assert_eq!(
        steps,
        answered.map(|(entry, line, said)| (entry.to_owned(), line, said))
    );
    Ok(())
}

/// A checkout of `origin` at `folder`.
fn checkout(folder: &Path, origin: &str) -> Outcome {
    let git = folder.join(".git");
    fs::create_dir_all(&git)?;
    fs::write(git.join("HEAD"), "ref: refs/heads/main\n")?;
    let config = format!(
        "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {origin}\n\tfetch = x\n[branch \"main\"]\n"
    );
    Ok(fs::write(git.join("config"), config)?)
}

/// The place is the newest call's that shows one, by its path before a repository it names; without one the task's one
/// repository, then the shell's folder. Break: ask the folder first.
#[test]
fn a_members_place_is_where_its_last_calls_work() -> Outcome {
    let root = tempfile::tempdir()?;
    let home = Home::at(root.path());
    let company = root.path().join("company");
    checkout(&company, "https://github.com/ada/company.git")?;
    checkout(
        &root.path().join("work/deployment"),
        "git@github.com:acme/infra.git",
    )?;
    let file = root.path().join("s.jsonl");
    let pull = |repo: &str| {
        format!("https://github.com/{repo}/pull/7").parse::<PullRequestRef>()
    };
    let opened = vec![pull("acme-labs/engine")?];
    let place = |calls: &[&str],
                 opened: &[PullRequestRef]|
     -> Result<Option<(String, By)>, Box<dyn Error>> {
        let calls: Vec<_> = calls.iter().map(|&command| (command, "ok")).collect();
        fs::write(&file, transcript(&calls, "")?)?;
        let place = Workplace::of(&file, opened.to_vec(), &company, &home)?;
        Ok(place.map(|place| (place.repository.to_string(), place.by)))
    };
    let infra = "acme/infra".to_owned();
    let folder = By::Path(root.path().join("work/deployment/new/file.yaml"));
    for calls in [
        [
            "ls",
            "cat > ~/work/deployment/new/file.yaml <<'E'\n/x\nE",
            "date",
        ],
        [
            "gh pr view 3 -R acme-labs/printer",
            "sh -c 'cat $HOME/work/deployment/new/file.yaml'",
            "ssh host 'ls ~/company'",
        ],
    ] {
        assert_eq!(
            place(&calls, &opened)?,
            Some((infra.clone(), folder.clone())),
            "{calls:?}"
        );
    }
    let named = Some(("acme-labs/printer".to_owned(), By::Named));
    assert_eq!(
        place(
            &["cd ~/work/deployment", "gh pr view 3 -R acme-labs/printer"],
            &opened
        )?,
        named
    );
    assert_eq!(
        place(&["date"], &opened)?,
        Some(("acme-labs/engine".to_owned(), By::Task))
    );
    let two = [opened[0].clone(), pull("acme-labs/parser")?];
    assert_eq!(
        place(&["date"], &two)?,
        Some(("ada/company".to_owned(), By::Folder))
    );
    Ok(())
}
