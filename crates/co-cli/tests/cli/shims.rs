//! `co gh-app`, the binary `bin/gh-app` becomes: each call answers or refuses before any token is minted, so no test
//! reads the App's real key. The minting answers are `co-command`'s `tests/ghapp.rs`, with a key each test makes.
//! `co shims`, the SessionStart line that puts a checkout's bin/shims first on PATH.

use co_cli::cmd::{
    env_file::{
        EnvFile,
        NoLine,
        StartAsk,
        StartLine,
        StartLines,
    },
    hook::{
        call::{
            ToolCall,
            ToolInput,
            ToolResponse,
        },
        lines::Lines,
        post::Conversation,
    },
    shims::{
        Checkout,
        OPENS,
        Tools,
    },
};
use co_command::{
    git::GitSettings,
    reads::{
        Answered,
        ReadRoute,
        Shown,
    },
    shim::{
        MOST_NESTED,
        NESTED,
    },
};
use co_core::{
    Build,
    Home,
    Pid as ProcessId,
    Proc,
    company::CHECKOUT,
    daemon::{
        Request,
        Route as _,
        Serves as _,
    },
};
use co_fixtures::{
    Program,
    github::Repo as _,
    tasks::{
        TaskFolder,
        URL,
    },
};
use co_run::ProgramFolders;
use rustix::process::{
    Pid,
    Signal,
    kill_process,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    error::Error,
    fs,
    io::{
        self,
        BufRead as _,
        BufReader,
        Write,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
        Stdio,
    },
};

use crate::{
    ran::short_home,
    settings::settings,
    stand_in::{
        Answer,
        StandIn,
    },
};

const ENV_FILE: &str = EnvFile::VAR;

/// `co gh-app <args>` with `input` on standard input.
fn gh_app(args: &[&str], input: &str) -> Result<Output, Box<dyn Error>> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("gh-app")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("no standard input")?
        .write_all(input.as_bytes())?;
    Ok(child.wait_with_output()?)
}

/// TestCredential.test_another_host_gets_nothing_and_a_missing_path_is_refused, through the binary: exit 0 with no
/// answer, and 1 with `gh-app: <why>` for a request with no path.
#[test]
fn another_host_gets_nothing_and_a_missing_path_is_refused() -> Result<(), Box<dyn Error>>
{
    for request in [
        "protocol=https\nhost=gitlab.com\npath=a/b.git\n",
        "protocol=http\nhost=github.com\npath=a/b.git\n",
        "protocol=https\nhost=github.com.evil.example\npath=ada/company.git\n",
    ] {
        let out = gh_app(&["git-credential", "get"], request)?;
        assert_eq!(
            (out.status.code(), out.stdout.as_slice()),
            (Some(0), &b""[..]),
            "{request}"
        );
    }
    let out = gh_app(
        &["git-credential", "get"],
        "protocol=https\nhost=github.com\n",
    )?;
    let said = String::from_utf8(out.stderr)?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        said.starts_with("gh-app: ")
            && said.contains("git config credential.https://github.com.useHttpPath true"),
        "{said}"
    );
    Ok(())
}

/// A call with no operation exits 2 with the usage, as argparse's `required=True` does.
#[test]
fn a_call_with_no_operation_exits_2() -> Result<(), Box<dyn Error>> {
    for args in [&[][..], &["git-credential"][..]] {
        let out = gh_app(args, "")?;
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8(out.stderr)?.contains("Usage: co gh-app"),
            "{args:?}"
        );
    }
    Ok(())
}

/// A checkout of a company with an App, its path holding a quote and a space, with a copy of the binary in its `bin`.
struct Copied {
    /// The checkout.
    checkout: PathBuf,
    /// The folder that holds it, removed when dropped.
    _folder: tempfile::TempDir,
}

impl Copied {
    fn new() -> Result<Copied, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let checkout = folder.path().canonicalize()?.join("it's here");
        fs::create_dir_all(checkout.join("bin/shims"))?;
        checkout
            .join("bin/co-test")
            .copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
        fs::write(checkout.join("bin/co-test.toml"), settings("company"))?;
        fs::create_dir(checkout.join("build"))?;
        fs::write(checkout.join("build/app.toml"), "")?;
        let clones = Command::new(checkout.join("bin/co-test"))
            .args(["hook", "clones"])
            .output()?;
        fs::create_dir(checkout.join("build/git-hooks"))?;
        fs::write(
            checkout.join("build/git-hooks/public.config"),
            clones.stdout,
        )?;
        Ok(Copied {
            checkout,
            _folder: folder,
        })
    }

    /// The whole settings of the example company, with a question about each change.
    fn asks(&self) -> Result<(), Box<dyn Error>> {
        let build = self.checkout.join("build");
        let whole = Build::compiled().path().join(".");
        let copied = Command::new("cp")
            .arg("-R")
            .args([whole, build.clone()])
            .status()?;
        assert!(copied.success(), "the settings are not copied");
        let questions = "author = \"Answer.\"\nasked_at_once = { small = 3, large = 5, lines = 100 }\n\
                         [[set]]\nname = \"any\"\nany = true\n[[set.question]]\nname = \"why\"\ntext = \"Why?\"\ncard = \"cards/developer.md:5\"\n";
        fs::write(build.join("questions.toml"), questions)?;
        Ok(())
    }

    /// `co shims` from the copy at `start`, or outside a session's start, in a session given co's git settings.
    fn shims(&self, start: Option<&Start>) -> Result<Output, Box<dyn Error>> {
        self.shims_with(start, GitSettings::SESSION.env())
    }

    /// `co shims` from the copy, in a session given `git` and no other git variable.
    fn shims_with(
        &self,
        start: Option<&Start>,
        git: BTreeMap<String, String>,
    ) -> Result<Output, Box<dyn Error>> {
        let mut command = Command::new(self.checkout.join("bin/co-test"));
        command.arg("shims").env_remove(ENV_FILE);
        for (name, _) in
            env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_"))
        {
            command.env_remove(name);
        }
        command.envs(git);
        if let Some(start) = start {
            command
                .env(ENV_FILE, &start.file)
                .env("HOME", start.home.path())
                .env("CO_STORE", &start.store);
        }
        Ok(command.output()?)
    }
}

/// A session's start under a home of its own: the file Claude Code names to a hook, and the store whose daemon it asks.
struct Start {
    home: tempfile::TempDir,
    store: PathBuf,
    file: PathBuf,
}

/// The shells that source a start's file: the sessions' own, zsh, where the machine has it, as macOS does.
#[cfg(target_os = "macos")]
const SHELLS: [&str; 3] = ["sh", "bash", "zsh"];
#[cfg(not(target_os = "macos"))]
const SHELLS: [&str; 2] = ["sh", "bash"];

impl Start {
    fn new() -> Result<Start, Box<dyn Error>> {
        let home = short_home();
        let folder = Home::at(home.path()).claude_session_env().join("c-1");
        fs::create_dir_all(&folder)?;
        let store = home.path().join("tasks");
        fs::create_dir(&store)?;
        Ok(Start {
            file: folder.join("sessionstart-hook-1.sh"),
            store,
            home,
        })
    }

    /// What the daemon of `checkout` answers a start's asks with.
    fn lines(&self, checkout: &Path) -> StartLines {
        let home = Home::at(self.home.path());
        StartLines {
            state: self.home.path().join("state"),
            build: Build::at(checkout.join("build")),
            home,
            checkout: Checkout(checkout.to_owned()),
        }
    }

    /// The daemon's folder of links, in a state folder of this home.
    fn tools(&self) -> Tools {
        Tools::of(
            &Home::at(self.home.path()),
            &self.home.path().join("state"),
            &ProgramFolders::default(),
        )
    }

    /// Listens as the store's daemon, and answers each ask with what `reply` says.
    fn served(&self, mut reply: impl FnMut(StartAsk) -> Answer + Send + 'static) {
        StandIn {
            home: self.home.path(),
            tasks: &self.store,
        }
        .serve(move |asked: Request<StartAsk>| reply(asked.ask));
    }

    /// The same with the daemon's own answers, for `checkout`.
    fn served_for(&self, checkout: &Path) {
        let lines = self.lines(checkout);
        self.served(move |ask| match lines.serve(ask) {
            Ok(()) => Answer::of(&()),
            Err(why) => Answer::refused(&why.to_string()),
        });
    }
}

/// A SessionStart has the daemon append the line that puts the checkout's bin/shims first on PATH, its
/// path single-quoted for the shell; the next start of the session leaves the file as it is.
/// Break: write the path unquoted; the shell splits it at the space.
/// Break: append a line the file holds; the second start repeats it.
/// Break: export without the `case`; sourcing the file twice puts bin/shims on PATH twice.
#[test]
fn a_session_start_puts_the_checkout_s_shims_first_on_path() -> Result<(), Box<dyn Error>>
{
    let copied = Copied::new()?;
    let start = Start::new()?;
    start.served_for(&copied.checkout);
    fs::write(&start.file, "export EARLIER=1\n")?;
    for _ in 0..2 {
        let out = copied.shims(Some(&start))?;
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"");
    }
    let shims = copied.checkout.join("bin/shims");
    let quoted = shims.display().to_string().replace('\'', "'\\''");
    let tools = start.tools();
    let [cargo, foundry] = &tools.hidden[..] else {
        return Err("two folders are hidden".into());
    };
    assert_eq!(
        fs::read_to_string(&start.file)?,
        format!(
            "export EARLIER=1\ncase \":$PATH:\" in :'{quoted}':'{tools}':*) ;; *) PATH=$(printf %s \"$PATH\" | awk -v \
             RS=: -v ORS=: -v f0='{cargo}' -v f1='{foundry}' '1 && $0 != f0 && $0 != f1'); export PATH='{quoted}':'{tools}':\"${{PATH%:}}\" \
             ;; esac\n",
            tools = tools.folder.display(),
            cargo = cargo.display(),
            foundry = foundry.display(),
        )
    );
    for shell in SHELLS {
        let path = Command::new(shell)
            .arg("-c")
            .arg(". \"$1\" && . \"$1\" && printf %s \"$PATH\"")
            .arg(shell)
            .arg(&start.file)
            .output()?;
        let path = String::from_utf8(path.stdout)?;
        assert!(
            path.starts_with(&format!("{}:", shims.display())),
            "{shell}: {path}"
        );
        let shims = shims.display().to_string();
        assert_eq!(
            path.split(':').filter(|folder| *folder == shims).count(),
            1,
            "{shell}: {path}"
        );
    }
    Ok(())
}

/// A checkout with `bin/builds`, the stand-ins of cargo and forge, puts it on PATH beside `bin/shims`, so that a member's
/// cargo meets the stand-in. Break: export `bin/shims` alone.
#[test]
fn a_session_start_puts_the_stand_ins_of_the_builds_on_path() -> Result<(), Box<dyn Error>>
{
    let copied = Copied::new()?;
    let builds = copied.checkout.join("bin/builds");
    fs::create_dir(&builds)?;
    let start = Start::new()?;
    start.served_for(&copied.checkout);
    let out = copied.shims(Some(&start))?;
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let quoted = |folder: &Path| folder.display().to_string().replace('\'', "'\\''");
    let shims = copied.checkout.join("bin/shims");
    let tools = start.tools();
    assert_eq!(
        fs::read_to_string(&start.file)?,
        format!(
            "case \":$PATH:\" in :'{shims}':'{builds}':'{tools}':*) ;; *) PATH=$(printf %s \"$PATH\" | awk -v RS=: -v \
             ORS=: -v f0='{cargo}' -v f1='{foundry}' '1 && $0 != f0 && $0 != f1'); export PATH='{shims}':'{builds}':'{tools}':\
             \"${{PATH%:}}\" ;; esac\n",
            shims = quoted(&shims),
            builds = quoted(&builds),
            tools = quoted(&tools.folder),
            cargo = quoted(&tools.hidden[0]),
            foundry = quoted(&tools.hidden[1]),
        )
    );
    Ok(())
}

/// Breaks: take a folder without cargo, forge, rustup and foundryup off PATH, or link its programs; read the settings
/// once for all starts; or give a start no line where they do not read.
#[test]
fn a_folder_of_other_programs_stays_on_path() -> Result<(), Box<dyn Error>> {
    let copied = Copied::new()?;
    let start = Start::new()?;
    let at = |below: &str| start.home.path().join(below);
    for (folder, program) in [
        (".cargo/bin", "cargo"),
        (".cargo/bin", "rustfmt"),
        (".node/bin", "node"),
        (".other/bin", "forge"),
        (".other/bin", "cast"),
    ] {
        fs::create_dir_all(at(folder))?;
        fs::write(at(folder).join(program), "#!/bin/sh\n")?;
    }
    let build = copied.checkout.join("build");
    fs::create_dir_all(&build)?;
    let lines = start.lines(&copied.checkout);
    let node = at(".node/bin").display().to_string();
    let cargo = at(".cargo/bin").display().to_string();
    for (settings, links) in [
        (
            "program_folders = [\"~/.node/bin\", \"~/.other/bin\", \"~/.cargo/bin\"]\n",
            &["cast", "rustfmt"][..],
        ),
        ("program_folders = 1\n", &["rustfmt"]),
    ] {
        fs::write(build.join("shell.toml"), settings)?;
        fs::write(&start.file, "")?;
        lines.serve(StartAsk {
            file: start.file.clone(),
            line: StartLine::Path,
        })?;
        let mut linked: Vec<_> = fs::read_dir(at("state/tools"))?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        linked.sort();
        assert_eq!(linked, links, "{settings}");
        for shell in SHELLS {
            let path = Command::new(shell)
                .args(["-c", ". \"$1\" && printf %s \"$PATH\"", shell])
                .arg(&start.file)
                .env("HOME", start.home.path())
                .env("PATH", format!("{node}:{cargo}:/usr/bin:/bin"))
                .output()?;
            let path = String::from_utf8(path.stdout)?;
            assert!(path.ends_with(&format!(":{node}:/usr/bin:/bin")), "{path}");
            assert!(!path.contains(&cargo), "{path}");
        }
    }
    Ok(())
}

/// A start whose links fail still gets the line with the checkout's own programs, and hears of the failure. Break: end
/// the start where the links fail.
#[test]
fn a_start_whose_links_fail_keeps_the_checkout_s_programs() -> Result<(), Box<dyn Error>>
{
    let copied = Copied::new()?;
    let start = Start::new()?;
    fs::write(start.home.path().join("state"), "no folder")?;
    let lines = start.lines(&copied.checkout);
    let said = lines.serve(StartAsk {
        file: start.file.clone(),
        line: StartLine::Path,
    });
    assert!(matches!(said, Err(NoLine::Unlaid { .. })), "{said:?}");
    let line = fs::read_to_string(&start.file)?;
    assert!(line.contains("bin/shims"), "{line}");
    Ok(())
}

/// A folder of programs that is a link gives no name of the folder it leads to, and the other's programs are linked all
/// the same. Break: read the folder through the link.
#[test]
fn a_folder_of_programs_that_is_a_link_gives_no_links() -> Result<(), Box<dyn Error>> {
    let start = Start::new()?;
    let tools = start.tools();
    let [cargo, foundry] = &tools.hidden[..] else {
        return Err("two folders are hidden".into());
    };
    let other = start.home.path().join("other");
    fs::create_dir_all(&other)?;
    fs::write(other.join("elsewhere"), "")?;
    fs::create_dir_all(cargo.parent().ok_or("no folder")?)?;
    symlink(&other, cargo)?;
    fs::create_dir_all(foundry)?;
    fs::write(foundry.join("cast"), "#!/bin/sh\n")?;
    tools.lay()?;
    let names: Vec<_> = fs::read_dir(&tools.folder)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<_>>()?;
    assert_eq!(names, ["cast"]);
    Ok(())
}

/// Sessions that start at once each get the links: the daemon lays for each on a thread of its own. Break: name the fresh
/// link by the process alone, and two lays meet on one name.
#[test]
fn starts_at_once_each_lay_the_links() -> Result<(), Box<dyn Error>> {
    let start = Start::new()?;
    let tools = start.tools();
    let [cargo, _] = &tools.hidden[..] else {
        return Err("two folders are hidden".into());
    };
    fs::create_dir_all(cargo)?;
    for name in ["rustfmt", "cargo-nextest", "cargo-deny", "clippy-driver"] {
        fs::write(cargo.join(name), "#!/bin/sh\n")?;
    }
    for _ in 0..20 {
        fs::remove_dir_all(&tools.folder).or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(error)
            }
        })?;
        let together = std::sync::Barrier::new(8);
        let laid: Vec<io::Result<()>> = std::thread::scope(|scope| {
            let lays: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        together.wait();
                        tools.lay()
                    })
                })
                .collect();
            lays.into_iter()
                .map(|lay| lay.join().expect("a lay ends"))
                .collect()
        });
        for one in laid {
            one?;
        }
        assert_eq!(
            fs::read_link(tools.folder.join("rustfmt"))?,
            cargo.join("rustfmt")
        );
    }
    Ok(())
}

/// A start takes the folders of rustup's and Foundry's programs off PATH and puts the daemon's links in their place:
/// each program of them by its name, but cargo, forge, rustup and foundryup. Breaks: leave `~/.cargo/bin` on PATH; link
/// cargo or rustup; or keep a link whose program is gone.
#[test]
fn a_session_start_puts_links_in_place_of_the_real_programs() -> Result<(), Box<dyn Error>>
{
    let copied = Copied::new()?;
    let start = Start::new()?;
    let tools = start.tools();
    let [cargo, foundry] = &tools.hidden[..] else {
        return Err("two folders are hidden".into());
    };
    for (folder, name) in [
        (cargo, "cargo"),
        (cargo, "rustup"),
        (cargo, "rustfmt"),
        (foundry, "forge"),
        (foundry, "anvil"),
    ] {
        fs::create_dir_all(folder)?;
        fs::write(folder.join(name), "#!/bin/sh\n")?;
    }
    fs::create_dir_all(&tools.folder)?;
    symlink(cargo.join("gone"), tools.folder.join("gone"))?;
    start.served_for(&copied.checkout);
    let out = copied.shims(Some(&start))?;
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut linked: Vec<String> = fs::read_dir(&tools.folder)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, io::Error>>()?;
    linked.sort();
    assert_eq!(linked, ["anvil", "rustfmt"]);
    assert_eq!(
        fs::read_link(tools.folder.join("rustfmt"))?,
        cargo.join("rustfmt")
    );
    let before = format!("/usr/bin:{}:/bin:{}", cargo.display(), foundry.display());
    for shell in SHELLS {
        let path = Command::new(shell)
            .arg("-c")
            .arg(". \"$1\" && . \"$1\" && printf %s \"$PATH\"")
            .arg(shell)
            .arg(&start.file)
            // The home's own files of the shell may change PATH.
            .env("HOME", start.home.path())
            .env("PATH", &before)
            .output()?;
        let path = String::from_utf8(path.stdout)?;
        let folders: Vec<&str> = path.split(':').collect();
        assert_eq!(
            folders,
            [
                copied
                    .checkout
                    .join("bin/shims")
                    .display()
                    .to_string()
                    .as_str(),
                tools.folder.display().to_string().as_str(),
                "/usr/bin",
                "/bin",
            ],
            "{shell}"
        );
    }
    Ok(())
}

/// The hook writes nothing itself, whatever its daemon does, and says when PATH stays as it is and why.
/// Break: append the line in the hook; the file is made.
/// Break: drop the daemon's error; the session hears nothing.
#[test]
fn a_session_start_leaves_its_file_to_the_daemon() -> Result<(), Box<dyn Error>> {
    let copied = Copied::new()?;
    let unwritten = |start: &Start| -> Result<String, Box<dyn Error>> {
        let out = copied.shims(Some(start))?;
        assert_eq!(out.status.code(), Some(0));
        assert!(!start.file.exists());
        Ok(String::from_utf8(out.stdout)?)
    };
    let stays = |why: &str| {
        format!(
            "co shims: PATH stays as it is, so git and gh are not the company's in this session: {why}\n"
        )
    };
    let idle = Start::new()?;
    idle.served(|_| Answer::of(&()));
    assert_eq!(unwritten(&idle)?, "");
    assert_eq!(unwritten(&Start::new()?)?, stays("co daemon not answering"));
    let refusing = Start::new()?;
    refusing.served(|_| Answer::refused("no room"));
    assert_eq!(unwritten(&refusing)?, stays("no room"));
    Ok(())
}

/// The daemon writes only into a file that Claude Code names to a hook, and through no link.
/// Break: take any path below the sessions' folder, or any at all; follow a link.
#[test]
fn the_daemon_writes_a_start_s_line_into_no_other_file() -> Result<(), Box<dyn Error>> {
    let start = Start::new()?;
    let checkout = Copied::new()?.checkout;
    let lines = start.lines(&checkout);
    let asks = |file: &Path| {
        lines.serve(StartAsk {
            file: file.to_owned(),
            line: StartLine::Nonomatch,
        })
    };
    let session = start.file.parent().ok_or("a folder")?.to_owned();
    let sessions = session.parent().ok_or("a folder")?.to_owned();
    fs::create_dir(session.join("deeper"))?;
    for other in [
        start.home.path().join(".zshrc"),
        sessions.join("sessionstart-hook-1.sh"),
        session.join("deeper/sessionstart-hook-1.sh"),
        session.join("../../sessionstart-hook-1.sh"),
        session.join("starter.sh"),
        session.join("sessionstart-hook-1.sh.bak"),
        session.join("sessionstart-hook-01.sh"),
        session.join("sessionstart-hook-+1.sh"),
        session.join("sessionstart-hook-256.sh"),
        PathBuf::from("sessionstart-hook-1.sh"),
    ] {
        let said = asks(&other);
        assert!(
            matches!(&said, Err(NoLine::NoStart { file, .. }) if *file == other),
            "{}: {said:?}",
            other.display()
        );
        assert!(!other.exists(), "{}", other.display());
    }

    let outside = start.home.path().join("outside");
    fs::create_dir(&outside)?;
    let led = outside.join("sessionstart-hook-1.sh");
    fs::write(&led, "")?;
    symlink(&led, &start.file)?;
    symlink(&outside, sessions.join("c-2"))?;
    for link in [
        start.file,
        sessions.join("c-2/sessionstart-hook-1.sh"),
        sessions.join("c-none/sessionstart-hook-1.sh"),
    ] {
        let said = asks(&link);
        assert!(
            matches!(said, Err(NoLine::Unwritten { .. })),
            "{}: {said:?}",
            link.display()
        );
    }
    assert_eq!(fs::read_to_string(&led)?, "");
    assert!(!sessions.join("c-none").exists());

    let plain = session.join("sessionstart-hook-2.sh");
    asks(&plain)?;
    assert_eq!(fs::read_to_string(&plain)?, "setopt nonomatch\n");
    Ok(())
}

/// Python's `shims` outside a SessionStart, with no file to append to: exit 0, nothing written.
#[test]
fn shims_with_no_env_file_writes_nothing() -> Result<(), Box<dyn Error>> {
    let out = Copied::new()?.shims(None)?;
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, b"");
    assert_eq!(out.stderr, b"");
    Ok(())
}

/// A session given git settings other than co's hears the first variable that differs and the settings entry that
/// fixes it, and its PATH line is written all the same. Break: drop the check; nothing is printed.
#[test]
fn a_session_given_other_git_settings_hears_the_first_difference()
-> Result<(), Box<dyn Error>> {
    let copied = Copied::new()?;
    let said = |git: BTreeMap<String, String>| -> Result<String, Box<dyn Error>> {
        let out = copied.shims_with(None, git)?;
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(String::from_utf8(out.stdout)?)
    };
    let heard = |at: &str| {
        format!("co shims: the session's git settings differ from co's at {at}\n")
    };
    let mut own = GitSettings::SESSION.env();
    own.insert("GIT_CONFIG_VALUE_1".to_owned(), "!own-helper".to_owned());
    let helper = format!(r#""!\"$HOME/{CHECKOUT}/bin/gh-app\" git-credential""#);
    assert_eq!(
        said(own)?,
        heard(&format!(
            "GIT_CONFIG_VALUE_1: set .claude/settings.json's env entry to {helper}"
        ))
    );
    let mut extra = GitSettings::SESSION.env();
    extra.insert(
        "GIT_CONFIG_KEY_9".to_owned(),
        "credential.helper".to_owned(),
    );
    assert_eq!(
        said(extra)?,
        heard("GIT_CONFIG_KEY_9: remove it from .claude/settings.json's env")
    );
    assert_eq!(
        said(BTreeMap::new())?,
        heard("GIT_CONFIG_COUNT: set .claude/settings.json's env entry to \"7\"")
    );
    Ok(())
}

/// git passes over an included file that is missing, so only this tells. Break: take a missing file for the right one.
#[test]
fn a_session_hears_that_the_public_clones_have_no_settings() -> Result<(), Box<dyn Error>>
{
    let copied = Copied::new()?;
    let file = copied.checkout.join("build/git-hooks/public.config");
    fs::write(&file, "# none\n")?;
    let said = |copied: &Copied| -> Result<String, Box<dyn Error>> {
        Ok(String::from_utf8(copied.shims(None)?.stdout)?)
    };
    let line = said(&copied)?;
    assert!(
        line.starts_with("co shims: ")
            && line.contains("public.config is not what `co hook clones` prints"),
        "{line}"
    );
    fs::remove_file(&file)?;
    assert_eq!(said(&copied)?, line);
    Ok(())
}

/// A gh shim that runs this build's `co gh-app gh`, and behind it on PATH a gh wrapper that logs each call and calls
/// gh back, which the shim takes for the real gh. The wrapper stops itself after 20 calls, so a shim that never stops
/// fails a test here instead of filling the machine with processes.
struct GhLoop {
    /// The folder that holds the shim, the wrapper and the log, removed when dropped.
    dir: tempfile::TempDir,
}

impl GhLoop {
    /// Calls past which the wrapper stops itself.
    const MOST_CALLS: usize = 20;

    fn new() -> Result<GhLoop, Box<dyn Error>> {
        let gh_loop = GhLoop {
            dir: tempfile::tempdir()?,
        };
        let shim = format!(
            "#!/bin/sh\n# co shim: the test's gh shim\nexec '{}' gh-app gh \"$@\"\n",
            env!("CARGO_BIN_EXE_co")
        );
        let calls = gh_loop.calls();
        let wrapper = format!(
            "#!/bin/sh\necho \"$*\" >> '{log}'\n[ $(( $(wc -l < '{log}') )) -gt {most} ] && exit 99\ngh \"$@\"\n",
            log = calls.display(),
            most = GhLoop::MOST_CALLS
        );
        for (folder, text) in [("shims", shim), ("wrapper", wrapper)] {
            let gh = gh_loop.dir.path().join(folder).join("gh");
            fs::create_dir(gh_loop.dir.path().join(folder))?;
            gh.script(&text)?;
        }
        Ok(gh_loop)
    }

    /// The wrapper's log: one line per call.
    fn calls(&self) -> PathBuf {
        self.dir.path().join("calls")
    }

    /// `gh <args>` through the shim, the shims first on PATH and the wrapper next.
    fn gh(&self, args: &[&str]) -> Result<Output, Box<dyn Error>> {
        let folder = |name: &str| self.dir.path().join(name).display().to_string();
        let path = format!("{}:{}:/usr/bin:/bin", folder("shims"), folder("wrapper"));
        Ok(Command::new(self.dir.path().join("shims/gh"))
            .args(args)
            .env("PATH", path)
            .env_remove(NESTED)
            .output()?)
    }
}

/// A gh wrapper that called gh back, taken by the shim for the real gh, ran the shim inside itself
/// until about 6,200 processes stood. The shim now stops at [`MOST_NESTED`], once the wrapper ran that many times.
/// Break: drop the bound; the wrapper stops itself at its 21st call and exits 99.
#[test]
fn a_gh_wrapper_that_calls_gh_back_stops_at_the_shim_s_bound()
-> Result<(), Box<dyn Error>> {
    let gh = GhLoop::new()?;
    let done = gh.gh(&["pr", "view", "9"])?;
    let stderr = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("calls gh back"), "{stderr}");
    let calls = fs::read_to_string(gh.calls())?;
    assert_eq!(
        calls.lines().count(),
        usize::try_from(MOST_NESTED)?,
        "{calls}"
    );
    assert!(calls.lines().all(|call| call == "pr view 9"), "{calls}");
    Ok(())
}

/// gh runs with the home the user database records, whatever the caller's `HOME` says. Break: hand the caller's on.
#[test]
fn gh_runs_with_the_user_s_own_home() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    folder
        .path()
        .join("gh")
        .stand_in("#!/bin/sh\necho \"$HOME\"\n")?;
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["gh-app", "gh", "pr", "view", "9", "-R", "someone/x"])
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .env_remove(NESTED)
        .output()?;
    let stderr = String::from_utf8(done.stderr)?;
    let own = format!("{}\n", Home::of_user()?.path().display());
    assert_eq!(String::from_utf8(done.stdout)?, own, "{stderr}");
    Ok(())
}

/// Our gh tells the hook of a call that it started a workflow, whatever line it was started by. Breaks: note another call of
/// gh; tell a call twice; or let a call that names no workflow, or that printed no link, take what one beside it started. No
/// App key stands here, so a start ends once it is noted, and each call is given the link that gh prints.
#[test]
fn a_call_that_starts_a_workflow_names_its_run_by_the_link_it_printed()
-> Result<(), Box<dyn Error>> {
    let link = "https://github.com/acme/site/actions/runs/7";
    let folder = tempfile::tempdir()?;
    let shims = folder.path().join("shims");
    let real = folder.path().join("real");
    for (at, text) in [
        (&real, "#!/bin/sh\n".to_owned()),
        (
            &shims,
            format!(
                "#!/bin/sh\n# co shim: the test's gh shim\nexec '{}' gh-app gh \"$@\"\n",
                env!("CARGO_BIN_EXE_co")
            ),
        ),
    ] {
        fs::create_dir(at)?;
        at.join("gh").script(&text)?;
    }
    let conversation: Conversation = "c-1".parse()?;
    let lines = Lines::of(&Home::at(folder.path()));
    let path = format!("{}:{}:/usr/bin:/bin", shims.display(), real.display());
    let call = |line: &str| -> Result<ToolCall, Box<dyn Error>> {
        Command::new("/bin/sh")
            .args(["-c", line])
            .env("PATH", &path)
            .env("HOME", folder.path())
            .env("CLAUDE_CODE_SESSION_ID", conversation.as_str())
            .env_remove(NESTED)
            .output()?;
        Ok(ToolCall {
            tool_name: "Bash".to_owned(),
            tool_input: ToolInput {
                command: Some(line.to_owned()),
                ..ToolInput::default()
            },
            tool_response: Some(ToolResponse {
                stdout: Some(link.to_owned()),
                ..ToolResponse::default()
            }),
            error: None,
        })
    };
    let run = BTreeSet::from([link.parse()?]);
    let start = "gh workflow run deploy.yml -R acme/site -f stage=test";
    let beside = call("gh run list -R acme/site")?;
    let mut linkless = call("gh workflow list -R acme/site")?;
    linkless.tool_response = None;
    for line in [
        start.to_owned(),
        format!("url=\"$({start})\"; echo \"$url\""),
        format!("sh -c '{start}'"),
        format!("sh <<'E'\n{start}\nE"),
        "gh workflow -R acme/site run deploy.yml".to_owned(),
    ] {
        let started = call(&line)?;
        for other in [&beside, &linkless] {
            assert_eq!(lines.started(&conversation, other), BTreeSet::new());
        }
        assert_eq!(lines.started(&conversation, &started), run, "{line}");
        let again = lines.started(&conversation, &started);
        assert_eq!(again, BTreeSet::new(), "told once: {line}");
    }
    for line in [
        "gh workflow view deploy.yml -R acme/site",
        "echo 'gh workflow run deploy.yml'; gh run list -R acme/site",
    ] {
        let other = call(line)?;
        assert_eq!(
            lines.started(&conversation, &other),
            BTreeSet::new(),
            "{line}"
        );
    }
    Ok(())
}

/// The writer hears what is wrong with its text before gh runs, or before the App refuses the call, as here on an
/// account it is not installed on. Break: print the lines after gh replaced this process.
#[test]
fn a_comment_s_bare_number_is_named_on_standard_error() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let gh = folder.path().join("gh");
    gh.stand_in("#!/bin/sh\n")?;
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .args([
            "gh-app",
            "gh",
            "pr",
            "comment",
            "9",
            "-R",
            "someone/x",
            "--body",
            "after #5",
        ])
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env_remove(NESTED)
        .output()?;
    let stderr = String::from_utf8(done.stderr)?;
    let said: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        said.first(),
        Some(
            &"gh-app: write each number in the comment as its full link, https://github.com/<owner>/<repo>/pull/<n>: #5"
        ),
        "{stderr}"
    );
    assert!(
        said.get(1).is_some_and(|line| line.contains("not someone")),
        "{stderr}"
    );
    assert_eq!(done.status.code(), Some(1));
    Ok(())
}

/// Break: end at the daemon's word that all the member's places are taken.
#[test]
fn a_read_waits_for_a_place_and_shows_the_daemon_s_answer() -> Result<(), Box<dyn Error>>
{
    let folder = TaskFolder::open();
    fs::create_dir_all(folder.root().join("T-0001"))?;
    let company = Copied::new()?;
    company.asks()?;
    let home = short_home();
    let stand_in = StandIn {
        home: home.path(),
        tasks: folder.root(),
    };
    let mut full = 2;
    stand_in.serve(move |request: Request<Vec<String>>| {
        if request.route != ReadRoute::NAME
            || request.ask != ["pr", "view", "--repo=o/r", "--", "9"]
        {
            return Answer::refused(&request.route);
        }
        if full > 0 {
            full -= 1;
            return Answer::of(&Answered::Full);
        }
        Answer::of(&Answered::Shown(Shown {
            out: "bread\n".to_owned(),
            err: "said\n".to_owned(),
            code: 8,
        }))
    });
    let bin = tempfile::tempdir()?;
    bin.path()
        .join("gh")
        .stand_in("#!/bin/sh\necho its own gh\n")?;
    let done = Command::new(company.checkout.join("bin/co-test"))
        .args(["gh-app", "gh", "pr", "view", "9", "-R", "o/r"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
        .env("HOME", home.path())
        .env("CO_STORE", folder.root())
        .output()?;
    assert_eq!(String::from_utf8(done.stdout)?, "bread\n");
    assert_eq!(String::from_utf8(done.stderr)?, "said\n");
    assert_eq!(done.status.code(), Some(8));
    Ok(())
}

/// A member's pull request in a repository of its task starts as a draft, whichever call opens it. Break: let the
/// member's call through; or compare its files with a branch `main`, which this repository lacks.
#[test]
fn a_member_s_pull_request_starts_as_a_draft() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let repo = task.repos.first().ok_or("a repository")?;
    let company = Copied::new()?;
    company.asks()?;
    company.checkout.init("main");
    let clone = tempfile::tempdir()?;
    clone.path().init("trunk");
    fs::write(clone.path().join("a.txt"), "one\n")?;
    clone.path().commit_paths(&["a.txt"], "a.txt");
    clone.path().holds_origins("trunk", "HEAD");
    let bin = short_home();
    let none_open = r#"{"data":{"repository":{"pullRequests":{"nodes":[]}}}}"#;
    bin.path()
        .join("gh")
        .stand_in(&format!("#!/bin/sh\necho '{none_open}'\n"))?;
    let open = |more: &[&str]| -> Result<String, Box<dyn Error>> {
        let done = Command::new(company.checkout.join("bin/co-test"))
            .args(["gh-app", "gh"])
            .args(more)
            .args(["--title", "Bread", "-R", repo.as_str()])
            .current_dir(clone.path())
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
            .env("HOME", bin.path())
            .env("CO_STORE", folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_developer")
            .env("CLAUDE_CODE_SESSION_ID", "claude-developer")
            .output()?;
        Ok(String::from_utf8(done.stderr)?)
    };
    let held = "gh-app: nothing is opened: a pull request starts as a draft";
    let said = open(&["pr", "create"])?;
    assert!(said.starts_with(held), "{said}");
    assert!(
        said.contains(&format!("co pr link {} <link>", task.id)),
        "{said}"
    );
    let said = open(&["pr", "create", "--draft"])?;
    assert!(
        !said.contains(held) && !said.contains("questions were not looked at"),
        "{said}"
    );
    // The daemon is asked with the changed files in hand, and none answers here.
    let asked =
        "no draft is opened: how many there are was not read: co daemon not answering";
    assert!(said.contains(asked), "{said}");
    let ready = "query=mutation { markPullRequestReadyForReview(input: {pullRequestId: 1}) { clientMutationId } }";
    let said = open(&["api", "graphql", "-f", ready])?;
    assert!(
        said.starts_with("gh-app: nothing is sent: a pull request"),
        "{said}"
    );
    Ok(())
}

/// Where nobody tells how many drafts there are, no call makes one more, and what the API opens is sent for no member, one
/// without a task too. gh does not start. Breaks: let a draft go on where the daemon does not answer, in a repository that
/// nobody here works on, or in one that is not on GitHub; or send an API call of a member without a task, or one that names
/// its repository by number.
#[test]
fn a_draft_that_nobody_counts_is_not_opened() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let repo = task.repos.first().ok_or("a repository")?.to_string();
    let company = Copied::new()?;
    company.asks()?;
    company.checkout.init("main");
    let bin = short_home();
    let ran = bin.path().join("ran");
    bin.path().join("gh").stand_in(&format!(
        "#!/bin/sh\ncase \"$1 $2\" in \"alias \"*|\"pr view\") ;; *) echo \"$@\" >> '{}' ;; esac\n",
        ran.display()
    ))?;
    let said = |session: &str, args: &[&str]| -> Result<String, Box<dyn Error>> {
        let done = Command::new(company.checkout.join("bin/co-test"))
            .args(["gh-app", "gh"])
            .args(args)
            .current_dir(bin.path())
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
            .env("HOME", bin.path())
            .env("CO_STORE", folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{session}"))
            .env("CLAUDE_CODE_SESSION_ID", format!("claude-{session}"))
            .output()?;
        assert!(!done.status.success(), "{args:?}");
        Ok(String::from_utf8(done.stderr)?)
    };
    for args in [
        &["pr", "create", "--draft", "--title", "x", "--body", "y"][..],
        &["pr", "revert", URL, "--draft"],
        &["pr", "ready", URL, "--undo=1"],
        &["pr", "reopen", URL],
    ] {
        for at in [&repo[..], "other/shop", "git.example.com/other/shop"] {
            let said = said("developer", &[args, &["-R", at]].concat())?;
            let held = "gh-app: no draft is opened: how many there are was not read: ";
            assert!(said.contains(held), "{args:?} {at:?}: {said}");
        }
    }
    let back = "query=mutation { convertPullRequestToDraft(input: {pullRequestId: 1}) { clientMutationId } }";
    for args in [
        &["api", "graphql", "-f", back][..],
        &["api", "repos/other/shop/pulls", "-F", "draft=true"],
        &["api", "repositories/7/pulls", "-F", "draft=true"],
    ] {
        for session in ["developer", "stranger"] {
            let said = said(session, args)?;
            let held = "gh-app: nothing is sent: a pull request";
            assert!(said.starts_with(held), "{session}, {args:?}: {said}");
        }
    }
    assert!(!ran.exists(), "{}", fs::read_to_string(&ran)?);
    Ok(())
}

/// A member that neither leads the task nor reviewed the pull request approves none by gh, whichever form the call has, and
/// gh does not start; a comment goes on. Breaks: leave the look out of the command, or run it for each review.
#[test]
fn a_member_who_reviewed_nothing_approves_no_pull_request() -> Result<(), Box<dyn Error>>
{
    let folder = TaskFolder::open();
    folder.staffed();
    let company = Copied::new()?;
    company.asks()?;
    company.checkout.init("main");
    let bin = tempfile::tempdir()?;
    let ran = bin.path().join("ran");
    bin.path().join("gh").stand_in(&format!(
        "#!/bin/sh\n[ \"$1\" = alias ] || echo \"$@\" >> '{}'\n",
        ran.display()
    ))?;
    let said = |args: &[&str]| -> Result<String, Box<dyn Error>> {
        let done = Command::new(company.checkout.join("bin/co-test"))
            .args(["gh-app", "gh"])
            .args(args)
            .current_dir(bin.path())
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
            .env("HOME", bin.path())
            .env("CO_STORE", folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_architect")
            .env("CLAUDE_CODE_SESSION_ID", "claude-architect")
            .output()?;
        assert!(!done.status.success(), "{args:?}");
        Ok(String::from_utf8(done.stderr)?)
    };
    let route = format!(
        "{}/reviews",
        URL.replace("https://github.com/", "repos/")
            .replace("/pull/", "/pulls/")
    );
    for args in [
        &["pr", "review", URL, "--approve"][..],
        &["api", &route, "-f", "event=APPROVE"],
    ] {
        let said = said(args)?;
        let held = format!("gh-app: {URL} is not approved: on GitHub a team lead");
        assert!(said.starts_with(&held), "{args:?}: {said}");
    }
    let untold = said(&["pr", "review", "--approve"])?;
    assert!(
        untold.starts_with("gh-app: nothing is approved: this call does not tell"),
        "{untold}"
    );
    assert!(!ran.exists(), "{}", fs::read_to_string(&ran)?);
    // No App stands behind the test, so a comment ends at its token.
    let comment = said(&["pr", "review", URL, "--comment", "-b", "x"])?;
    assert!(!comment.contains("approved"), "{comment}");
    Ok(())
}

/// `co timeout`, which `bin/shims/timeout` runs: the command gets its own options, and its code comes back; 124 when it
/// ran too long, with nothing on standard error. It does not get the checkout `bin/co` named to co.
/// Break: read a word after the command as co's own; `-c` is refused.
/// Break: leave `CO_CHECKOUT` in the command's environment; it prints `/w`.
#[test]
fn a_command_runs_under_a_time_limit() -> Result<(), Box<dyn Error>> {
    let timeout = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("timeout")
            .args(args)
            .output()
    };
    let out = timeout(&["20", "sh", "-c", "echo $0 $1; exit 3", "-k", "--help"])?;
    assert_eq!(
        (out.status.code(), String::from_utf8(out.stdout)?.as_str()),
        (Some(3), "-k --help\n")
    );
    let out = timeout(&["-k", "5", "-s", "INT", "0.2s", "sleep", "60"])?;
    assert_eq!(
        (out.status.code(), out.stderr.as_slice()),
        (Some(124), &b""[..])
    );
    let out = timeout(&["20", "/no/such/command"])?;
    assert_eq!(out.status.code(), Some(127));
    assert!(
        String::from_utf8(out.stderr)?
            .starts_with("timeout: /no/such/command did not start")
    );
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["timeout", "20", "sh", "-c", "echo \"[$CO_CHECKOUT]\""])
        .env("CO_CHECKOUT", "/w")
        .output()?;
    assert_eq!(String::from_utf8(out.stdout)?, "[]\n");
    Ok(())
}

/// A signal that asks co to end reaches the command, which stands in a group of its own.
/// Break: hear one signal less; it ends co and the command runs on.
#[test]
fn a_signal_to_co_timeout_reaches_the_command() -> Result<(), Box<dyn Error>> {
    for (name, signal) in [
        ("TERM", Signal::TERM),
        ("INT", Signal::INT),
        ("HUP", Signal::HUP),
        ("QUIT", Signal::QUIT),
    ] {
        // Between two short sleeps the shell runs its trap whenever the signal came; one that comes as `wait` begins
        // is heard only at the end of what it waits for. The shell's word on each sleep the signal ends is dropped, and
        // the shell ends by itself where no signal reaches it.
        let script = format!(
            "exec 2>/dev/null; trap 'exit 9' {name}; echo up; for n in $(seq 200); do sleep 0.1; done"
        );
        let mut co = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["timeout", "20", "sh", "-c", &script])
            .stdout(Stdio::piped())
            .spawn()?;
        let mut up = String::new();
        BufReader::new(co.stdout.take().ok_or("no standard output")?)
            .read_line(&mut up)?;
        kill_process(Pid::from_child(&co), signal)?;
        assert_eq!(
            (up.as_str(), co.wait()?.code()),
            ("up\n", Some(9)),
            "{name}"
        );
    }
    Ok(())
}

/// A checkout without `bin/shims` leaves PATH as it is and says what belongs there. Break: export the folder anyway,
/// and PATH starts with a folder nobody has.
#[test]
fn a_checkout_without_shims_leaves_path_and_says_what_belongs_there()
-> Result<(), Box<dyn Error>> {
    let copied = Copied::new()?;
    let shims = copied.checkout.join("bin/shims");
    fs::remove_dir(&shims)?;
    let start = Start::new()?;
    start.served_for(&copied.checkout);
    let out = copied.shims(Some(&start))?;
    assert_eq!(out.status.code(), Some(0));
    let said = String::from_utf8(out.stdout)?;
    assert!(
        said.starts_with(&format!(
            "co shims: no folder {}, so PATH stays as it is.",
            shims.display()
        )) && said.contains("co gh-app gh"),
        "{said}"
    );
    assert!(!start.file.exists());
    Ok(())
}

/// Breaks: go by the words alone, which any program can have, or by the program alone; or look past the parent.
#[test]
fn a_program_of_co_is_told_by_the_process_above() {
    let of = |pid: i32, exe: &str, argv: &[&str]| Proc {
        pid: ProcessId(pid),
        ppid: ProcessId(pid - 1),
        exe: exe.to_owned(),
        argv: argv.iter().map(|&word| word.to_owned()).collect(),
        env: None,
        since: 0,
    };
    let own = || of(9, "/opt/co", &["co", "gh-app", "gh", "pr", "create"]);
    let live = |exe: &str| of(8, exe, &["co", "page", "live"]);
    assert!(OPENS.started(&[own(), live("/opt/co")]));
    for other in [
        vec![own()],
        vec![own(), live("/bin/sh")],
        vec![own(), of(8, "/opt/co", &["co", "page"])],
        vec![own(), of(8, "/bin/sh", &["sh"]), live("/opt/co")],
        vec![of(9, "", &["co"]), live("")],
    ] {
        assert!(!OPENS.started(&other), "{other:?}");
    }
}
