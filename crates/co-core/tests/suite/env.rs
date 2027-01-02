//! A child's environment as this process holds it, a value that is not UTF-8 included.

use std::{
    collections::BTreeMap,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::PermissionsExt,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command as Spawn,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    System,
};
use co_fixtures::Program as _;

const NAME: &str = "CO_ENV_NOT_UTF8";
const VALUE: &[u8] = b"caf\xe9";

/// A variable that is not UTF-8 reaches a child byte for byte: this binary runs [`inherited_by_the_child`] with the variable set. Break: build
/// `Env::current` from `std::env::vars()`, and it panics.
#[test]
fn a_variable_that_is_not_utf8_reaches_the_child_unchanged() {
    let ran = Spawn::new(env::current_exe().expect("this test binary"))
        .args(["env::inherited_by_the_child", "--exact", "--ignored"])
        .env(NAME, OsStr::from_bytes(VALUE))
        .output()
        .expect("the test binary runs");
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
}

/// The half [`a_variable_that_is_not_utf8_reaches_the_child_unchanged`] runs with the variable set.
#[test]
#[ignore = "its parent test runs it with the variable set"]
fn inherited_by_the_child() {
    let env = Env::current();
    assert_eq!(
        env.0.get(OsStr::new(NAME)).map(|v| v.as_bytes()),
        Some(VALUE)
    );
    let argv = ["/usr/bin/printenv", NAME].map(String::from);
    let done = System::default()
        .run(&Command::new(argv, Duration::from_secs(10)).env(env))
        .expect("printenv runs");
    assert_eq!(done.stdout, [VALUE, b"\n"].concat());
}

/// A program started with the system's environment sees its two variables, and what is set beside them, alone.
#[test]
fn a_program_with_the_system_s_environment_gets_nothing_of_this_process() {
    let printed = |env: Env| {
        let command = Command::new(["/usr/bin/env".to_owned()], Duration::from_secs(10));
        let done = System::default().run(&command.env(env)).expect("env runs");
        let said = String::from_utf8(done.stdout).expect("text");
        let mut lines: Vec<String> = said.lines().map(str::to_owned).collect();
        lines.sort_unstable();
        lines
    };
    let own = ["HOME=/var/empty", "PATH=/usr/bin:/bin"];
    assert_eq!(printed(Env::system()), own);
    let beside = Env::system().with([("LANG", "C"), ("HOME", "/nowhere")]);
    assert_eq!(
        printed(beside),
        ["HOME=/nowhere", "LANG=C", "PATH=/usr/bin:/bin"]
    );
}

/// The PATH `path`, as co's own gh and git get it on a machine whose developer tools stand in `tools`.
fn real(path: &str, tools: &Path) -> OsString {
    let env = Env(BTreeMap::from([(
        OsString::from("PATH"),
        OsString::from(path),
    )]));
    env.real_with(tools)
        .0
        .remove(OsStr::new("PATH"))
        .expect("a PATH")
}

/// The PATH for co's own gh and git keeps an empty entry wherever it stands. Break: write a separator only after a non-empty kept entry, and `:/usr/bin` loses its
/// leading one.
#[test]
fn an_empty_path_entry_survives_in_every_place() {
    for path in [":/usr/bin", "/usr/bin:", "/bin::/usr/bin"] {
        assert_eq!(real(path, Path::new("/no/tools")), path);
    }
}

/// The developer tools' git comes before the system's stub and after every folder the caller put ahead of it, once,
/// for co's git starts co again as its credential helper. Breaks: the tools at PATH's front; the tools once more.
#[test]
fn the_developer_tools_git_stands_once_right_before_the_system_s() {
    let tools = tempfile::tempdir().expect("a folder");
    fs::File::create(tools.path().join("git")).expect("a git");
    let with = format!("/opt/homebrew/bin:{}:/usr/bin:/bin", tools.path().display());
    assert_eq!(
        real("/opt/homebrew/bin:/usr/bin:/bin", tools.path()),
        with.as_str()
    );
    assert_eq!(real(&with, tools.path()), with.as_str());
}

/// Breaks: tools without a git on PATH; tools on a PATH that leaves the system's programs out.
#[test]
fn a_path_stays_as_it_is_where_no_tools_git_or_no_system_folder_stands() {
    let tools = tempfile::tempdir().expect("a folder");
    assert_eq!(real("/usr/bin:/bin", tools.path()), "/usr/bin:/bin");
    fs::File::create(tools.path().join("git")).expect("a git");
    assert_eq!(
        real("/opt/homebrew/bin:/bin", tools.path()),
        "/opt/homebrew/bin:/bin"
    );
}

/// A company shim is no gh: its folder leaves the PATH of the gh co runs itself, and the search goes on to the program
/// behind it, or its bare name. Breaks: take any program of that name; answer the
/// bare name always.
#[test]
fn a_company_shim_is_never_the_real_tool() {
    let dir = tempfile::tempdir().expect("a folder");
    let [shims, bin] = ["shims", "bin"].map(|name| dir.path().join(name));
    for (folder, text) in [
        (&shims, "#!/bin/sh\n# co shim\nexit 1\n"),
        (&bin, "#!/bin/sh\n"),
    ] {
        fs::create_dir(folder).expect("a folder");
        folder.join("gh").script(text).expect("a program");
    }
    let path = env::join_paths([&shims, &bin]).expect("a PATH");
    let env = Env(BTreeMap::from([(OsString::from("PATH"), path)]));

    assert_eq!(env.which_real("gh", dir.path()), Some(bin.join("gh")));
    assert_eq!(env.real_tool("gh", dir.path()), bin.join("gh"));
    assert_eq!(
        env.real_tool("git", dir.path()),
        PathBuf::from("git"),
        "none on this PATH"
    );
    assert_eq!(
        env.real().0.get(OsStr::new("PATH")),
        Some(&bin.into_os_string())
    );
}

/// What co starts itself builds with the real cargo and forge, never the stand-ins that send a member's build to the
/// queue. Break: keep a folder whose cargo or forge is a company shim.
#[test]
fn the_folders_of_the_stand_ins_of_cargo_and_forge_leave_the_path_of_what_co_starts() {
    let dir = tempfile::tempdir().expect("a folder");
    let [cargo, forge, bin] = ["cargo", "forge", "bin"].map(|name| dir.path().join(name));
    for (folder, program) in [(&cargo, "cargo"), (&forge, "forge")] {
        fs::create_dir(folder).expect("a folder");
        folder
            .join(program)
            .script("#!/bin/sh\n# co shim\nexit 2\n")
            .expect("a stand-in");
    }
    fs::create_dir(&bin).expect("a folder");
    let path = env::join_paths([&cargo, &forge, &bin]).expect("a PATH");
    let env = Env(BTreeMap::from([(OsString::from("PATH"), path)]));

    assert_eq!(
        env.real().0.get(OsStr::new("PATH")),
        Some(&bin.into_os_string())
    );
}

/// Breaks: take a file that nobody may run; read a relative folder from this process's own; look a
/// name with a folder in it up; read this process's PATH.
#[test]
fn a_bare_name_starts_the_program_its_own_path_names_first() {
    let dir = tempfile::tempdir().expect("a folder");
    for (folder, says) in [("first", "first"), ("second", "second"), ("near", "near")] {
        let folder = dir.path().join(folder);
        fs::create_dir(&folder).expect("a folder");
        let program = folder.join("told-by-path");
        program
            .script(&format!("#!/bin/sh\necho {says}\n"))
            .expect("a program");
    }
    let unfit = dir.path().join("first/told-by-path");
    fs::set_permissions(&unfit, fs::Permissions::from_mode(0o644)).expect("its mode");
    let [first, second] = ["first", "second"].map(|folder| dir.path().join(folder));
    let near = PathBuf::from("near");
    fs::create_dir(second.join("near")).expect("a folder");
    let below = second.join("near/told-by-path");
    below.script("#!/bin/sh\necho below\n").expect("a program");
    for (name, folders, says) in [
        ("told-by-path", [&first, &second], "second\n"),
        ("told-by-path", [&near, &second], "near\n"),
        ("near/told-by-path", [&first, &second], "near\n"),
    ] {
        let path = env::join_paths(folders).expect("a PATH");
        let command = Command::new([name.to_owned()], Duration::from_secs(20))
            .cwd(dir.path())
            .env(Env(BTreeMap::from([(OsString::from("PATH"), path)])));
        let done = System::default().run(&command).expect("a run");
        assert_eq!(String::from_utf8_lossy(&done.stdout), says);
    }
}

#[test]
fn a_gh_on_its_own_login_gets_no_token_of_the_callers() {
    let named = |names: &[&str]| {
        Env(names.iter().map(|name| (name.into(), "x".into())).collect())
    };
    let env = named(&["GH_TOKEN", "GITHUB_TOKEN", "GH_HOST", "PATH"]);
    assert_eq!(env.without_tokens(), named(&["GH_HOST", "PATH"]));
}
