//! A woken member's claude flags.

use std::{
    ffi::OsString,
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
};

use co_core::{
    Build,
    Home,
    RoleSettings,
};
use co_staff::{
    profile::Profile,
    servers::WakeServers,
};

/// A home with a member's clone in the work folder.
fn home() -> (tempfile::TempDir, Home) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let home = Home::at(dir.path());
    fs::create_dir_all(home.work().join("dev-2").join("clone"))
        .expect("the member's folder");
    (dir, home)
}

/// The profile of a member whose role is `role` of the sample.
fn sample(role: &str) -> Profile {
    let roles = Build::compiled().role_settings().expect("roles.toml reads");
    Profile::new("x-1", *roles.get(role).expect("a role of the sample"))
}

/// The directories the flags add.
fn added(flags: &[OsString]) -> Vec<PathBuf> {
    flags
        .iter()
        .filter_map(|flag| flag.to_str()?.strip_prefix("--add-dir=").map(PathBuf::from))
        .collect()
}

#[test]
fn a_developers_wake_names_only_its_own_folder_and_loads_no_server_or_unused_tool() {
    let (_dir, home) = home();
    let flags = Profile::new("dev-2", RoleSettings::default())
        .argv(&home, &WakeServers::default());
    assert_eq!(added(&flags), [home.work().join("dev-2")]);
    assert!(flags.contains(&OsString::from("--strict-mcp-config")));
    assert_eq!(
        flags[0],
        OsString::from(
            "--disallowedTools=Artifact,ArtifactComments,ArtifactData,DesignSync,CronCreate,CronDelete,CronList,\
             ScheduleWakeup,RemoteTrigger,PushNotification,SendUserFile,NotebookEdit,LSP,Skill,SearchPlugins,\
             SuggestPluginInstall,SuggestSkills,ListPlugins,ListSkills,SearchSkills,AskUserQuestion,EnterPlanMode,\
             ExitPlanMode"
        )
    );
}

/// Break: leave the folder in the system prompt, which then differs between two members of a role.
#[test]
fn a_wake_s_system_prompt_names_no_folder() {
    let (_dir, home) = home();
    let flags = sample("developer").argv(&home, &WakeServers::default());
    let same = OsString::from("--exclude-dynamic-system-prompt-sections");
    assert!(flags.contains(&same), "{flags:?}");
}

/// Breaks: have the company's list replace the shipped one whole; leave a tool out that it takes back; or take two names for
/// one.
#[test]
fn a_company_takes_a_tool_back_and_adds_one() {
    let folder = tempfile::tempdir().expect("a folder");
    let written = |rows: &str| {
        fs::write(
            folder.path().join("wake.toml"),
            format!("[unused_tools]\n{rows}"),
        )
        .expect("a file");
        WakeServers::of(&Build::at(folder.path()))
    };
    let shipped = WakeServers::default();
    let mut expected = shipped.unused_tools();
    assert!(expected.contains(&"Skill"), "{expected:?}");
    expected.retain(|tool| *tool != "Skill");
    expected.push("WebSearch");

    let own = written("Skill = false\nWebSearch = true\n").expect("the tools");
    assert_eq!(own.unused_tools(), expected);

    for name in ["\"Skill,Bash\"", "\"--print\"", "\"Skill Bash\""] {
        let refused = written(&format!("{name} = true\n"))
            .expect_err(name)
            .to_string();
        assert!(refused.contains("is no tool's name"), "{refused}");
    }
}

#[test]
fn on_call_and_the_process_contractor_keep_their_servers() {
    let (_dir, home) = home();
    for role in ["on-call", "process-contractor"] {
        assert!(
            !sample(role)
                .argv(&home, &WakeServers::default())
                .contains(&OsString::from("--strict-mcp-config")),
            "{role}"
        );
    }
}

/// Break: hand the servers to the roles without `--strict-mcp-config` alone, or to those with it alone.
#[test]
fn every_role_is_handed_the_servers_of_wake_toml() {
    let (_dir, home) = home();
    let servers = WakeServers::of(&Build::compiled()).expect("wake.toml reads");
    let handed = |role: &str, servers: &WakeServers| {
        let flags = sample(role).argv(&home, servers);
        let handed = flags
            .iter()
            .filter_map(|flag| flag.to_str()?.strip_prefix("--mcp-config="));
        handed.map(str::to_owned).collect::<Vec<_>>()
    };
    for role in ["developer", "on-call", "process-contractor"] {
        assert_eq!(handed(role, &servers), [servers.to_string()], "{role}");
        assert!(handed(role, &WakeServers::default()).is_empty(), "{role}");
    }
}

#[test]
fn a_wake_runs_at_its_roles_effort() {
    let (_dir, home) = home();
    let effort = |role: &str| {
        let flags = sample(role).argv(&home, &WakeServers::default());
        let at = flags.iter().position(|flag| flag == "--effort")?;
        flags.get(at + 1)?.to_str().map(str::to_owned)
    };
    for role in ["team-lead", "reviewer", "architect", "security-auditor"] {
        assert_eq!(effort(role).as_deref(), Some("high"), "{role}");
    }
    for role in [
        "developer",
        "release-operator",
        "performance-engineer",
        "process-contractor",
        "assistant",
        "manager",
    ] {
        assert_eq!(effort(role).as_deref(), Some("medium"), "{role}");
    }
}

#[test]
fn a_name_that_climbs_or_a_linked_folder_adds_no_directory() {
    let (_dir, home) = home();
    symlink(home.work(), home.work().join("linked")).expect("a link");
    fs::create_dir(home.watcher()).expect("the watcher's folder");
    fs::create_dir(home.work().join("review-pass")).expect("the passes' folder");
    let added: Vec<(&str, Vec<PathBuf>)> = [
        "..",
        "dev-2/../..",
        "linked",
        "absent",
        "watcher",
        "review-pass",
        "Dev-2",
        "dev--2",
        "-dev",
    ]
    .into_iter()
    .map(|name| {
        (
            name,
            added(
                &Profile::new(name, RoleSettings::default())
                    .argv(&home, &WakeServers::default()),
            ),
        )
    })
    .filter(|(_, added)| !added.is_empty())
    .collect();
    assert_eq!(added, []);
}

/// Claude reads the servers as its `--mcp-config` writes them. A company without the table hands a wake none, and a
/// header, which a token could stand in, has no place in it. Break: name the helper `headers_helper` in the JSON too.
#[test]
fn the_wake_servers_read_as_claude_takes_them() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert!(WakeServers::of(&build).expect("no wake.toml").is_empty());

    let servers = WakeServers::of(&Build::compiled()).expect("wake.toml reads");
    assert_eq!(
        servers.to_string(),
        r#"{"mcpServers":{"maps":{"type":"http","url":"http://127.0.0.1:7000/mcp","headersHelper":"${HOME}/acme/maps-headers.sh"}}}"#
    );

    let header = "[server.maps]\nurl = \"http://127.0.0.1:7000/mcp\"\nheaders = { Authorization = \"Bearer t\" }\n";
    fs::write(folder.path().join("wake.toml"), header).expect("a file");
    WakeServers::of(&build).expect_err("a header in the file");
}
