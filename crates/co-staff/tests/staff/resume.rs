//! A member's wake, run against a `claude` script on its `PATH`.

use std::{
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read,
    },
    os::unix::fs::PermissionsExt,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::{
        LazyLock,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Build,
    Home,
    Pid,
    RoleSettings,
};
use co_fixtures::{
    Program,
    logs::Warnings,
    staff::hired,
    store::GitStore,
};
use co_session::summon::WAKE_LIMIT;
use co_staff::{
    profile::Profile,
    servers::WakeServers,
    wake::{
        Resume,
        WakeError,
        Woken,
    },
};
use co_store::{
    roster::FOLDER,
    store::{
        Store,
        StoreError,
    },
};
use nix::{
    sys::stat::Mode,
    unistd::mkfifo,
};

/// A folder with `bin/claude` in it, a resume whose wakes find that claude first, and a store whose staff holds
/// `local_peer` as the developer dev-2.
struct Fake {
    dir: tempfile::TempDir,
    resume: Resume,
    git: GitStore,
    store: Store,
}

impl Fake {
    /// A claude that runs `body` as a shell script; `$OUT` is the folder it may write into.
    fn claude(body: &str) -> Fake {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).expect("a bin folder");
        let script = bin.join("claude");
        let out = dir.path().display();
        script
            .script(&format!("#!/bin/sh\nOUT='{out}'\n{body}\n"))
            .expect("the script");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let env: Vec<(OsString, OsString)> = [
            ("PATH", path.as_str()),
            ("HOME", "/Users/someone"),
            ("GH_TOKEN", "ghs_secret"),
            ("ANTHROPIC_API_KEY", "sk-secret"),
            ("CLAUDE_CODE_OAUTH_TOKEN", "real-token"),
            ("HTTPS_PROXY", "http://other:1"),
        ]
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect();
        let resume = Resume {
            co: "co".to_owned(),
            model: "m".to_owned(),
            folder: dir.path().join("wakes"),
            home: Home::at("/Users/someone"),
            build: Build::compiled(),
            settings: None,
            env,
            deadline: WAKE_LIMIT.unsigned_abs(),
        };
        let git = GitStore::open();
        let store = git.store();
        Fake::log(&store, &HIRED);
        Fake {
            dir,
            resume,
            git,
            store,
        }
    }

    /// Adds `line` to `store`'s staff log.
    fn log(store: &Store, line: &str) {
        store
            .log(FOLDER, "hire", |_| {
                Ok::<_, StoreError>(vec![line.to_owned()])
            })
            .expect("a staff line");
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Wakes `member` for a message: its answer, and the pids it launched.
    fn wake(&self, member: &str) -> (Result<Option<String>, WakeError>, Vec<u32>) {
        let unread = ["M-0001".to_owned()];
        let wake = Woken {
            member,
            claude: "c-peer",
            empty: false,
            cwd: self.dir.path(),
            unread: &unread,
        };
        let mut pids = Vec::new();
        let answer = self.resume.launch(&self.store, &wake, &mut |pid| {
            pids.push(pid);
            Ok(())
        });
        (answer, pids)
    }

    /// Each run's arguments, one file per run, as the script wrote them.
    fn argvs(&self) -> Vec<Vec<String>> {
        let mut runs: Vec<PathBuf> = fs::read_dir(self.dir.path())
            .expect("the folder")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("argv."))
            })
            .collect();
        runs.sort();
        runs.iter()
            .map(|run| {
                fs::read_to_string(run)
                    .expect("its arguments")
                    .lines()
                    .map(String::from)
                    .collect()
            })
            .collect()
    }
}

/// Records each run's arguments in `argv.<pid>`, its environment in `env`, and prints `result`.
fn recording(result: &str) -> String {
    format!(
        "printf '%s\\n' \"$@\" > \"$OUT/argv.$$\"\nenv > \"$OUT/env\"\nprintf '%s' '{result}'"
    )
}

static HIRED: LazyLock<String> = LazyLock::new(|| {
    hired(
        "2026-12-17T10:33:00+00:00",
        "local_peer",
        "dev-2",
        "developer",
    )
});

const PROMPT: &str = "1 unread company messages (M-0001). Run `co msg inbox`, act on them, and answer with `co msg send \
                      <sender> --re <id> --body-file -`; a notice needs no answer.";

/// The flags a wake starts with come from `roles.toml` as it stands then. Break: refuse the wake where the file
/// does not read, or say nothing of it.
#[test]
fn a_wake_reads_its_roles_settings_and_falls_back_to_the_defaults() {
    let folder = tempfile::tempdir().expect("a build folder");
    let high = "[role.developer]\neffort = \"high\"\nuser_servers = true\n";
    let cases = [
        (Some(high), "high", true, ""),
        (Some("[role.developer]\n"), "medium", false, ""),
        (Some("[role.manager]\n"), "medium", false, "no such role"),
        (
            Some("[role.developer]\neffort = \"hgih\"\n"),
            "medium",
            false,
            "do not read",
        ),
        (None, "medium", false, "do not read"),
    ];
    for (roles, effort, servers, warned) in cases {
        let file = folder.path().join("roles.toml");
        match roles {
            Some(text) => fs::write(&file, text).expect("the roles"),
            None => fs::remove_file(&file).expect("no roles"),
        }
        let mut fake = Fake::claude(&recording(r#"{"session_id": "c-next"}"#));
        fake.resume.build = Build::at(folder.path());
        let ((answer, _), log) = Warnings::during(|| fake.wake("local_peer"));
        assert_eq!(answer, Ok(Some("c-next".to_owned())), "{roles:?}");
        let argvs = fake.argvs();
        let argv = argvs.last().expect("a wake");
        assert!(
            argv.windows(2).any(|pair| pair == ["--effort", effort]),
            "{roles:?}: {argv:?}"
        );
        assert_eq!(
            !argv.iter().any(|flag| flag == "--strict-mcp-config"),
            servers,
            "{roles:?}"
        );
        assert!(log.contains(warned), "{roles:?}: {log}");
        assert_eq!(
            log.contains("the default settings hold"),
            !warned.is_empty(),
            "{roles:?}: {log}"
        );
    }
}

/// Breaks: go by the tool servers of the start, and a member's tools are those of an older file; or start a claude without
/// them where the file does not read.
#[test]
fn a_wake_goes_by_the_tool_servers_that_the_build_names_then() {
    let mut fake = Fake::claude(&recording(r#"{"session_id": "c-next"}"#));
    let build = tempfile::tempdir().expect("a folder");
    fake.resume.build = Build::at(build.path());
    let file = build.path().join("wake.toml");
    assert!(fake.wake("local_peer").0.is_ok(), "no file, no server");
    fs::write(&file, "[server.browser]\n").expect("a server without its address");
    let (answer, pids) = fake.wake("local_peer");
    let why = answer.expect_err("the file does not read").to_string();
    assert!(why.contains("wake.toml"), "{why}");
    assert!(pids.is_empty(), "no claude starts");
}

#[test]
fn a_wake_continues_its_conversation_with_its_profile_and_its_prompt_last_in_its_own_environment()
 {
    let fake = Fake::claude(&recording(r#"{"session_id": "c-next"}"#));
    let (answer, pids) = fake.wake("local_peer");
    assert_eq!(answer, Ok(Some("c-next".to_owned())));
    assert_eq!(pids.len(), 1);
    let servers = WakeServers::of(&fake.resume.build).expect("wake.toml reads");
    let flags =
        Profile::new("dev-2", RoleSettings::default()).argv(&fake.resume.home, &servers);
    assert!(
        !flags.is_empty(),
        "a developer's wake refuses its unused tools"
    );
    assert!(!servers.is_empty(), "the wake is handed a server");
    let mut expected: Vec<String> = [
        "-p",
        "--resume",
        "c-peer",
        "--model",
        "m",
        "--output-format",
        "json",
        "--setting-sources",
        "user",
    ]
    .map(String::from)
    .into();
    expected.extend(flags.iter().map(|flag| flag.to_string_lossy().into_owned()));
    expected.extend(["--thinking-display", "summarized", PROMPT].map(String::from));
    assert_eq!(fake.argvs(), [expected]);
    let mut env: Vec<String> = fs::read_to_string(fake.path("env"))
        .expect("the environment")
        .lines()
        .filter(|line| {
            !line.starts_with("PWD=")
                && !line.starts_with("SHLVL=")
                && !line.starts_with("_=")
        })
        .map(String::from)
        .collect();
    env.sort();
    let path = format!("PATH={}:/usr/bin:/bin", fake.path("bin").display());
    let mut expected = vec![
        "CLAUDE_CODE_AUTO_COMPACT_WINDOW=400000".to_owned(),
        "CLAUDE_CODE_HOST_SESSION_ID=local_peer".to_owned(),
        "CO_WATCHER_WAKE=1".to_owned(),
        "HOME=/Users/someone".to_owned(),
        "HTTPS_PROXY=http://127.0.0.1:8080".to_owned(),
        "NODE_EXTRA_CA_CERTS=/Users/someone/.proxy/ca.pem".to_owned(),
        path,
    ];
    expected.sort();
    assert_eq!(env, expected, "no token, key or proxy of the watcher's own");
    let mode = fs::metadata(fake.path("wakes"))
        .expect("the wakes folder")
        .permissions()
        .mode();
    assert_eq!(
        mode & 0o077,
        0,
        "a wake's output is its own account's alone"
    );
}

/// A wake reads the user's settings and the file it is given, none of the folder it starts in, and none starts while
/// that file is gone. Break: name no sources, or only for the staff's members, and the folder's own file holds too; or
/// start without the file, and the session runs without its hooks.
#[test]
fn a_wake_is_given_its_settings_file_and_none_starts_without_it() {
    for member in ["local_peer", "local_no_staff"] {
        let mut fake = Fake::claude(&recording(r#"{"session_id": "c-next"}"#));
        let file = fake.path("settings.json");
        fake.resume.settings = Some(file.clone());
        let gone = WakeError::Failed(format!(
            "the settings file {} is not there",
            file.display()
        ));
        assert_eq!(fake.wake(member), (Err(gone), vec![]), "{member}");
        assert_eq!(fake.argvs(), Vec::<Vec<String>>::new(), "{member}");

        fs::write(&file, "{}").expect("a settings file");
        let (answer, _) = fake.wake(member);
        assert_eq!(answer, Ok(Some("c-next".to_owned())), "{member}");
        let file = file.to_str().expect("a plain path");
        let given = ["--setting-sources", "user", "--settings", file];
        let argvs = fake.argvs();
        assert!(argvs[0].windows(4).any(|flags| flags == given), "{argvs:?}");
    }
}

#[test]
fn a_wake_runs_again_without_the_thinking_flags_once_claude_refuses_them() {
    let refusals = [
        "error: unknown option '--thinking-display'",
        "error: option '--thinking-display <display>' argument 'summarized' is invalid. Allowed choices are omitted, \
         highlights.",
    ];
    for refusal in refusals {
        let body = format!(
            "case \"$*\" in *--thinking-display*) printf '%s\\n' \"$@\" > \"$OUT/argv.1\"; echo \"{refusal}\" >&2; exit 1;; esac\n{}",
            recording(r#"{"session_id": "c-next"}"#).replace("argv.$$", "argv.2")
        );
        let fake = Fake::claude(&body);
        let (answer, pids) = fake.wake("local_peer");
        assert_eq!(
            answer,
            Ok(Some("c-next".to_owned())),
            "the wake runs either way"
        );
        assert_eq!(pids.len(), 2);
        let argvs = fake.argvs();
        let thinking: Vec<bool> = argvs
            .iter()
            .map(|argv| argv.iter().any(|a| a == "--thinking-display"))
            .collect();
        assert_eq!(thinking, [true, false]);
        assert!(
            argvs
                .iter()
                .all(|argv| argv.last().map(String::as_str) == Some(PROMPT)),
            "the prompt stays last"
        );
    }
}

#[test]
fn a_wake_that_exits_0_with_an_error_failed_and_one_that_fails_otherwise_runs_once() {
    let fake = Fake::claude(&recording(
        r#"{"is_error": true, "result": "401", "session_id": "c-next"}"#,
    ));
    assert_eq!(
        fake.wake("local_peer").0,
        Err(WakeError::Failed("claude exit 0: 401".to_owned()))
    );
    let fake = Fake::claude("echo \"error: unknown option '--resume-x'\" >&2\nexit 1");
    let (answer, pids) = fake.wake("local_peer");
    assert_eq!(
        answer,
        Err(WakeError::Failed(
            "claude exit 1: error: unknown option '--resume-x'".to_owned()
        ))
    );
    assert_eq!(pids.len(), 1);
}

#[test]
fn a_late_claude_is_stopped_and_an_unlaunchable_one_is_a_failed_wake() {
    let mut fake = Fake::claude("sleep 30");
    fake.resume.deadline = Duration::from_secs(1);
    let (answer, pids) = fake.wake("local_peer");
    assert_eq!(
        answer,
        Err(WakeError::Failed(
            "claude ran past 1 s and was stopped".to_owned()
        ))
    );
    let pid = i32::try_from(pids[0]).expect("a pid");
    assert!(Pid(pid).read().is_none(), "the late claude is gone");
    let mut fake = Fake::claude("");
    fake.resume.env.retain(|(name, _)| name != "PATH");
    fake.resume.env.push(("PATH".into(), "/nowhere".into()));
    assert!(
        matches!(fake.wake("local_peer").0, Err(WakeError::Failed(why)) if why.starts_with("cannot run claude: "))
    );
}

#[test]
fn a_late_claude_is_stopped_with_the_commands_it_runs() {
    // A command claude runs in the background, in claude's group, as a Bash command or an MCP server runs. It holds
    // the write end of `held` while it runs, and claude hands its pid through `child`: both are FIFOs, so each open
    // waits for the test's, and the deadline counts only once the command runs.
    let mut fake =
        Fake::claude("sleep 30 > \"$OUT/held\" &\necho $! > \"$OUT/child\"\nwait");
    for fifo in ["child", "held"] {
        mkfifo(&fake.path(fifo), Mode::S_IRWXU).expect("a FIFO");
    }
    fake.resume.deadline = Duration::from_secs(1);
    let unread = ["M-0001".to_owned()];
    let wake = Woken {
        member: "local_peer",
        claude: "c-peer",
        empty: false,
        cwd: fake.dir.path(),
        unread: &unread,
    };
    let mut ran = None;
    let answer = fake.resume.launch(&fake.store, &wake, &mut |_| {
        let child = fs::read_to_string(fake.path("child"))?;
        ran = Some((child, File::open(fake.path("held"))?));
        Ok(())
    });
    assert_eq!(
        answer,
        Err(WakeError::Failed(
            "claude ran past 1 s and was stopped".to_owned()
        ))
    );
    let (child, mut held) = ran.expect("claude handed its command's pid");
    // The FIFO reads to its end once its one writer, the command, has exited.
    let (ended, end) = mpsc::channel();
    thread::spawn(move || drop(ended.send(held.read_to_end(&mut Vec::new()))));
    let ended = end.recv_timeout(Duration::from_secs(10));
    assert!(
        matches!(ended, Ok(Ok(0))),
        "the late claude's command {} still runs: {ended:?}",
        child.trim()
    );
}

#[test]
fn a_wake_whose_process_is_not_recorded_is_stopped() {
    let fake = Fake::claude("sleep 30");
    let unread = ["M-0001".to_owned()];
    let wake = Woken {
        member: "local_peer",
        claude: "c",
        empty: false,
        cwd: Path::new("/"),
        unread: &unread,
    };
    let mut pid = 0;
    let answer = fake.resume.launch(&fake.store, &wake, &mut |launched| {
        pid = launched;
        Err(io::Error::other("disk full"))
    });
    assert_eq!(
        answer,
        Err(WakeError::Failed("cannot run claude: disk full".to_owned()))
    );
    assert!(
        Pid(i32::try_from(pid).expect("a pid")).read().is_none(),
        "its claude is stopped"
    );
}

#[test]
fn a_wake_leads_a_process_group_of_its_own() {
    let fake = Fake::claude(&format!(
        "ps -o pgid= -p $$ > \"$OUT/pgid\"\n{}",
        recording("{}")
    ));
    let (_, pids) = fake.wake("local_peer");
    let pgid = fs::read_to_string(fake.path("pgid")).expect("its group");
    assert_eq!(
        pgid.trim(),
        pids[0].to_string(),
        "launchd's kill of the watcher's group never reaches it"
    );
}

#[test]
fn a_gone_wake_answers_by_the_result_it_printed() {
    let fake = Fake::claude("");
    let folder = &fake.resume.folder;
    fs::create_dir_all(folder).expect("the wakes folder");
    let result = folder.join("local_peer.json");
    for (printed, answer) in [
        ("", Err(WakeError::Cut)),
        ("{}", Err(WakeError::Cut)),
        ("[1]", Err(WakeError::Cut)),
        (
            r#"{"is_error": true, "result": "401"}"#,
            Err(WakeError::Failed("claude: 401".to_owned())),
        ),
        (
            r#"{"is_error": true}"#,
            Err(WakeError::Failed(
                "claude: an error with no result".to_owned(),
            )),
        ),
        (r#"{"session_id": "c-next"}"#, Ok(Some("c-next".to_owned()))),
        (r#"{"type": "result"}"#, Ok(None)),
        (
            r#"{"is_error": true, "result": ["x"]}"#,
            Err(WakeError::Failed(
                "claude: an error with no result".to_owned(),
            )),
        ),
        (r#"{"is_error": null}"#, Ok(None)),
        (r#"{"session_id": 7}"#, Ok(None)),
        (
            r#"{"is_error": false, "usage": "x", "session_id": "c-next"}"#,
            Ok(Some("c-next".to_owned())),
        ),
    ] {
        fs::write(&result, printed).expect("a result");
        assert_eq!(fake.resume.ended("local_peer"), answer, "{printed}");
    }
    assert_eq!(fake.resume.ended("local_absent"), Err(WakeError::Cut));
}

#[test]
fn a_wakes_last_call_context_counts_its_last_iteration_alone() {
    let fake = Fake::claude("");
    let folder = &fake.resume.folder;
    fs::create_dir_all(folder).expect("the wakes folder");
    let result = folder.join("local_peer.json");
    let read = r#"{"total_cost_usd": 38.45, "usage": {"input_tokens": 900, "cache_read_input_tokens": 3000000,
        "cache_creation_input_tokens": 50000, "iterations": [
        {"input_tokens": 5, "cache_read_input_tokens": 90000, "cache_creation_input_tokens": 10},
        {"input_tokens": 2, "cache_read_input_tokens": 263199, "cache_creation_input_tokens": 1107, "type": "message"}]}}"#;
    fs::write(&result, read).expect("a result");
    assert_eq!(fake.resume.context("local_peer"), Some(264_308));
    for broken in [
        "{}",
        r#"{"usage": {}}"#,
        r#"{"usage": {"iterations": []}}"#,
        r#"{"usage": {"iterations": ["x"]}}"#,
        r#"{"usage": {"iterations": [{"input_tokens": 2}]}}"#,
        r#"{"usage": "x"}"#,
        r#"{"usage": {"iterations": [{"input_tokens": 18446744073709551615, "cache_read_input_tokens": 1, "cache_creation_input_tokens": 0}]}}"#,
        r#"{"usage": {"iterations": [{"input_tokens": -1, "cache_read_input_tokens": 1, "cache_creation_input_tokens": 0}]}}"#,
    ] {
        fs::write(&result, broken).expect("a result");
        assert_eq!(fake.resume.context("local_peer"), None, "{broken}");
    }
}

#[test]
fn a_session_the_staff_does_not_hold_wakes_with_no_flag_but_its_settings() {
    let fake = Fake::claude(&recording("{}"));
    fake.wake("local_other").0.expect("a wake");
    let argv = &fake.argvs()[0];
    let settings = ["--setting-sources", "user"];
    assert_eq!(argv[7..9], settings);
    assert_eq!(argv[9..], ["--thinking-display", "summarized", PROMPT]);
}

#[test]
fn a_roster_that_does_not_read_fails_the_wake_and_starts_no_claude() {
    let fake = Fake::claude(&recording("{}"));
    Fake::log(&fake.store, "{torn");
    let (answer, pids) = fake.wake("local_peer");
    let Err(WakeError::Failed(why)) = answer else {
        panic!("a torn roster woke {answer:?}");
    };
    assert!(
        why.starts_with("the session profile of local_peer did not read: "),
        "{why}"
    );
    assert_eq!((pids, fake.argvs()), (vec![], Vec::<Vec<String>>::new()));
    assert!(fake.git.status().is_empty(), "nothing else written");
}

#[test]
fn a_member_id_that_is_no_plain_file_name_wakes_nothing() {
    let fake = Fake::claude(&recording("{}"));
    for member in ["", ".hidden", "../climb", "a/b"] {
        let (answer, pids) = fake.wake(member);
        assert!(
            matches!(answer, Err(WakeError::Failed(why)) if why.contains("is no member id")),
            "{member}"
        );
        assert!(pids.is_empty());
        assert_eq!(fake.resume.ended(member), Err(WakeError::Cut));
        assert_eq!(fake.resume.context(member), None);
    }
    assert!(!fake.path("climb.json").exists());
}

#[test]
fn the_fake_claude_runs() {
    let fake = Fake::claude("echo ran");
    let out = Command::new(fake.path("bin/claude"))
        .output()
        .expect("the script runs");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
}

/// Breaks: let claude name an empty conversation, and the member's chat in the app opens one that nobody goes on in; or name one
/// that is in use, which claude refuses.
#[test]
fn an_empty_wake_begins_under_the_name_it_is_given_where_none_lies_there() {
    const NAME: &str = "11111111-1111-4111-8111-111111111111";
    for lies in [false, true] {
        let mut fake = Fake::claude(&recording(r#"{"session_id": "c-next"}"#));
        fake.resume.home = Home::at(fake.path("home"));
        if lies {
            let folder = fake.resume.home.claude_projects().join("-work");
            fs::create_dir_all(&folder).expect("a project");
            fs::write(folder.join(format!("{NAME}.jsonl")), "").expect("a transcript");
        }
        let wake = Woken {
            member: "local_peer",
            claude: NAME,
            empty: true,
            cwd: fake.dir.path(),
            unread: &["M-0001".to_owned()],
        };
        let woken = fake.resume.launch(&fake.store, &wake, &mut |_| Ok(()));
        assert_eq!(woken, Ok(Some("c-next".to_owned())));
        let argvs = fake.argvs();
        let named = argvs[0]
            .windows(2)
            .any(|pair| pair == ["--session-id", NAME]);
        assert_eq!(named, !lies, "{argvs:?}");
        assert!(!argvs[0].iter().any(|flag| flag == "--resume"), "{argvs:?}");
    }
}
