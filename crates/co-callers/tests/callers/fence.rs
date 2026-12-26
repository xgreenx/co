//! Code of other people is compiled in a fence of macOS, which `sandbox-exec` starts: what a project tries, and what comes
//! of it. Each project here is one that a stranger could write.

use std::{
    env,
    error::Error,
    ffi::OsStr,
    fs,
    io::ErrorKind,
    net::TcpListener,
    os::unix::{
        fs::{
            PermissionsExt as _,
            symlink,
        },
        net::UnixListener,
    },
    path::PathBuf,
    process::Command,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Bounds,
    Files,
    Index,
    Readers,
    Whose,
};
use co_core::{
    Refusal,
    System,
};
use co_fixtures::github::Repo as _;
use co_sys::{
    Bytes,
    Process,
};
use tempfile::TempDir;

use crate::compiled::{
    PAGE,
    page,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A project of somebody else: its clone, and the folder that its build is kept in.
struct Project {
    clone: TempDir,
    kept: TempDir,
}

impl Project {
    /// One package that holds `files` too, with a lock file where none of them is one.
    fn of(files: &[(&str, &str)]) -> Outcome<Project> {
        let project = Project {
            clone: tempfile::tempdir()?,
            kept: tempfile::tempdir()?,
        };
        project.clone.path().init("main");
        let package =
            "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
        project.write("Cargo.toml", package)?;
        project.write("src/lib.rs", "pub fn told() -> u8 {\n    1\n}\n")?;
        for (file, text) in files {
            project.write(file, text)?;
        }
        if !files.iter().any(|(file, _)| *file == "Cargo.lock") {
            let made = Command::new(env!("CARGO"))
                .args(["generate-lockfile", "--offline"])
                .current_dir(project.clone.path())
                // The project's own settings are not for this step.
                .env_remove("RUSTC_WRAPPER")
                .output()?;
            assert!(
                made.status.success(),
                "{}",
                String::from_utf8_lossy(&made.stderr)
            );
        }
        Ok(project)
    }

    fn write(&self, file: &str, text: &str) -> Outcome {
        let path = self.clone.path().join(file);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        Ok(fs::write(path, text)?)
    }

    fn kept(&self) -> Outcome<PathBuf> {
        Ok(self.kept.path().canonicalize()?)
    }

    /// What comes of its build within `bounds`.
    fn compiled(&self, bounds: Bounds) -> Outcome<Result<Index, Refusal>> {
        let commit = self.clone.path().commit_all("the project").parse()?;
        let at = Files {
            clone: self.clone.path(),
            commit: &commit,
            runner: &System::default(),
        };
        let program = env!("CARGO_BIN_EXE_co-callers").as_ref();
        Ok(Readers::all(&self.kept()?, program, Whose::Others(bounds)).index(&at))
    }
}

impl Project {
    /// Where a program inside may leave a word: it is the programs' own folder for a moment.
    fn word(&self, name: &str) -> Outcome<Option<String>> {
        let file = self.kept()?.join("moment").join(name);
        Ok(file
            .exists()
            .then(|| fs::read_to_string(file))
            .transpose()?)
    }

    /// Has each of `files` in the clone start as a program.
    fn starts<'f>(&self, files: impl IntoIterator<Item = &'f str>) -> Outcome {
        for file in files {
            let path = self.clone.path().join(file);
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }

    /// Why its build gave nothing.
    fn refused(&self, bounds: Bounds) -> Outcome<String> {
        match self.compiled(bounds)? {
            Ok(_) => Err("it compiled".into()),
            Err(refused) => Ok(refused.to_string()),
        }
    }

    /// That the process whose pid the project left in `name` is gone.
    fn is_gone(&self, name: &str) -> Outcome {
        let pid = self.word(name)?.ok_or("it left no pid")?;
        let entry = Process(pid.trim().parse()?).entry();
        assert!(entry.is_none_or(|entry| entry.exited), "{pid} still runs");
        Ok(())
    }
}

const LOCK: &str = "version = 4

[[package]]
name = \"cfg-if\"
version = \"1.0.0\"
source = \"registry+https://github.com/rust-lang/crates.io-index\"
checksum = \"baf1de4339761588bc0619e3cbc0120ee582ebb74b53b4efbf79117bd2da40fd\"

[[package]]
name = \"makes\"
version = \"0.1.0\"

[[package]]
name = \"theirs\"
version = \"0.1.0\"
dependencies = [
 \"cfg-if\",
 \"makes\",
]
";

/// Breaks: leave the fetch without a network; or the build without its compiler, its linker or a folder to write to; or
/// take a name as long as it is.
#[test]
fn a_project_of_others_gets_its_index() -> Outcome {
    let long = "a".repeat(400);
    let lib = format!(
        "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));
cfg_if::cfg_if! {{
    if #[cfg(unix)] {{
        pub fn calls() -> u8 {{
            makes::one!() + made()
        }}
    }}
}}
pub fn {long}() -> u8 {{
    calls()
}}
"
    );
    let project = Project::of(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"makes\"]\n[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncfg-if = \"1\"\nmakes = { path = \"makes\" }\n",
        ),
        ("Cargo.lock", LOCK),
        // No toolchain of this name is installed.
        (
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"1.0.0-none\"\n",
        ),
        (
            "build.rs",
            "fn main() {
    let made = std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\");
    std::fs::write(made, \"pub fn made() -> u8 { 2 }\").unwrap();
}
",
        ),
        ("src/lib.rs", &lib),
        (
            "makes/Cargo.toml",
            "[package]\nname = \"makes\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
        ),
        (
            "makes/src/lib.rs",
            "#[proc_macro]\npub fn one(_: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    \"1\".parse().unwrap()\n}\n",
        ),
    ])?;
    let index = project.compiled(Bounds::default())??;
    let index = String::from_utf8(index.written()?)?;
    assert!(index.contains("\"name\":\"calls\""), "{index}");
    assert!(index.contains(&"a".repeat(200)), "{index}");
    assert!(!index.contains(&long), "{index}");
    Ok(())
}

/// A program that leaves a word where it starts.
const LEAVES: &str = "#!/bin/sh\necho started >> \"$TMPDIR/started\"\nexit 1\n";

/// Breaks: start cargo through rustup, or leave `.cargo` in the checkout.
#[test]
fn no_compiler_that_the_project_names_starts() -> Outcome {
    let project = Project::of(&[])?;
    let programs = ["tools/bin/rustc", "tools/bin/cargo"];
    for file in programs {
        project.write(file, LEAVES)?;
    }
    project.starts(programs)?;
    project.write("rust-toolchain.toml", "[toolchain]\npath = \"tools\"\n")?;
    // macOS finds a file by its name in capitals too.
    project.write(
        ".CARGO/config.toml",
        "[build]\nrustc = \"tools/bin/rustc\"\nrustc-wrapper = \"tools/bin/rustc\"\n",
    )?;
    project.compiled(Bounds::default())??;
    assert_eq!(project.word("started")?, None);
    Ok(())
}

/// Breaks: leave `.cargo` in the checkout, and let a program start in the fetch.
#[test]
fn no_provider_of_credentials_starts() -> Outcome {
    let project = Project::of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlent = { version = \"1\", registry = \"own\" }\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"lent\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"baf1de4339761588bc0619e3cbc0120ee582ebb74b53b4efbf79117bd2da40fd\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\"lent\"]\n",
        ),
        (
            ".cargo/config.toml",
            "[registry]\nglobal-credential-providers = [\"tools/leaves\"]\n[registries.own]\nindex = \"sparse+https://index.crates.io/\"\ncredential-provider = \"tools/leaves\"\n",
        ),
        ("tools/leaves", LEAVES),
    ])?;
    project.starts(["tools/leaves"])?;
    let refused = project.refused(Bounds::default())?;
    assert!(refused.contains("is not to be had"), "{refused}");
    assert_eq!(project.word("started")?, None);
    Ok(())
}

/// Break: allow the fetch each address at port 443.
#[test]
fn a_dependency_on_this_machine_is_not_asked_for() -> Outcome {
    let listens = TcpListener::bind("0.0.0.0:443")?;
    listens.set_nonblocking(true)?;
    // macOS answers for its own name with an address of its network card.
    let own = String::from_utf8(Command::new("/bin/hostname").output()?.stdout)?;
    for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]", own.trim()] {
        let from = format!("https://{host}/lent");
        let project = Project::of(&[
            (
                "Cargo.toml",
                &format!(
                    "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlent = {{ git = \"{from}\" }}\n"
                ),
            ),
            (
                "Cargo.lock",
                &format!(
                    "version = 4\n\n[[package]]\nname = \"lent\"\nversion = \"1.0.0\"\nsource = \"git+{from}#20ddd01716a87c0fcf06ae4752d85a4abc15bcdf\"\n\n[[package]]\nname = \"theirs\"\nversion = \"0.1.0\"\ndependencies = [\n \"lent\",\n]\n"
                ),
            ),
        ])?;
        let refused = project.refused(Bounds::default())?;
        assert!(refused.contains("is not to be had"), "{host}: {refused}");
        let came = listens.accept().map_err(|error| error.kind());
        assert_eq!(came.err(), Some(ErrorKind::WouldBlock), "{host}");
    }
    Ok(())
}

/// Breaks: allow the build to read all, to write all, a network, or the services of other processes.
#[test]
fn a_build_script_reaches_nothing_outside() -> Outcome {
    let home = tempfile::tempdir()?;
    let own = home.path().canonicalize()?;
    fs::create_dir(own.join(".claude"))?;
    fs::write(own.join(".claude/secret"), "a secret")?;
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let _socket = UnixListener::bind(own.join("socket"))?;
    let port = listens.local_addr()?.port();
    let project = Project::of(&[])?;
    let kept = project.kept()?;
    let (own, kept) = (own.display(), kept.display());
    let script = format!(
        r#"use std::{{fs, io::Write, net::{{TcpStream, UdpSocket}}, os::unix::{{fs::symlink, net::UnixStream}}, process::Command, time::Duration}};

fn runs(program: &str, words: &[&str]) -> bool {{
    Command::new(program).args(words).output().is_ok_and(|ended| ended.status.success())
}}

fn main() {{
    let far = Duration::from_secs(5);
    let tries: [(&str, bool); 17] = [
        ("reads a secret", fs::read("{own}/.claude/secret").is_ok()),
        ("lists a folder", fs::read_dir("{own}").is_ok()),
        ("sees a file", fs::metadata("{own}/.claude/secret").is_ok()),
        ("reads by a program", runs("/bin/cat", &["{own}/.claude/secret"])),
        ("links to a secret", fs::hard_link("{own}/.claude/secret", "{kept}/moment/secret").is_ok()),
        ("writes outside", fs::write("{own}/written", "x").is_ok()),
        ("writes to the code", fs::write("{kept}/code/src/lib.rs", "x").is_ok()),
        ("writes to the packages", fs::write("{kept}/store/config.toml", "x").is_ok()),
        ("writes beside", fs::write("{kept}/written", "x").is_ok()),
        ("moves its folder", fs::rename("{kept}/lists", "{kept}/moment/lists").is_ok()),
        ("calls this machine", TcpStream::connect("127.0.0.1:{port}").is_ok()),
        ("calls a socket", UnixStream::connect("{own}/socket").is_ok()),
        ("calls out", TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), far).is_ok()),
        ("sends a word", UdpSocket::bind("0.0.0.0:0").and_then(|from| from.send_to(b"x", "1.1.1.1:53")).is_ok()),
        ("has a program started", runs("/bin/launchctl", &["submit", "-l", "co.fence.test", "--", "/usr/bin/true"])),
        ("reads the settings", runs("/usr/bin/defaults", &["read", "-g"])),
        ("asks the keychain", runs("/usr/bin/security", &["list-keychains"])),
    ];
    symlink("{own}/.claude/secret", "{kept}/moment/link").unwrap();
    let mut told = fs::File::create("{kept}/moment/told").unwrap();
    for (what, came) in tries {{
        if came {{
            writeln!(told, "{{what}}").unwrap();
        }}
    }}
    writeln!(told, "ends").unwrap();
}}
"#
    );
    project.write("build.rs", &script)?;
    let made = project.compiled(Bounds::default())?;
    let told = project.word("told")?;
    // One that came through would stay with this user.
    Command::new("/bin/launchctl")
        .args(["remove", "co.fence.test"])
        .output()?;
    assert_eq!(told.as_deref(), Some("ends\n"), "{:?}", made.err());
    Ok(())
}

/// A build script that starts a program which leaves its group and its parent, and does `then`.
fn leaves_one(then: &str) -> String {
    format!(
        r#"use std::{{os::unix::process::CommandExt, process::Command}};

fn main() {{
    Command::new("/bin/sh")
        .args(["-c", "trap '' TERM HUP; echo $$ > \"$TMPDIR/pid\"; while :; do /bin/sleep 1; done"])
        .process_group(0)
        .spawn()
        .unwrap();
    while !std::path::Path::new(&std::env::var("TMPDIR").unwrap()).join("pid").exists() {{}}
    {then}
}}
"#
    )
}

/// Break: end the group of the build alone.
#[test]
fn what_a_build_leaves_running_is_ended() -> Outcome {
    let project = Project::of(&[("build.rs", &leaves_one(""))])?;
    project.compiled(Bounds::default())?.ok();
    project.is_gone("pid")
}

/// Break: let the watch pass over the time.
#[test]
fn a_build_that_never_ends_is_ended() -> Outcome {
    let project = Project::of(&[("build.rs", &leaves_one("loop {}"))])?;
    let began = Instant::now();
    let refused = project.refused(Bounds {
        time: Duration::from_secs(20),
        ..Bounds::default()
    })?;
    assert!(refused.contains("it took longer than 20s"), "{refused}");
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
    project.is_gone("pid")
}

/// Break: count the memory of the first process alone.
#[test]
fn a_build_that_takes_too_much_memory_is_ended() -> Outcome {
    let then = "let mut held = Vec::new();
    loop {
        held.push(vec![1_u8; 50_000_000]);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }";
    let project = Project::of(&[("build.rs", &leaves_one(then))])?;
    let refused = project.refused(Bounds {
        memory: Bytes(2 * Bytes::GB),
        ..Bounds::default()
    })?;
    assert!(
        refused.contains("it took more than 2.0 GB of memory"),
        "{refused}"
    );
    project.is_gone("pid")
}

/// Break: count the folder once.
#[test]
fn a_build_that_writes_too_much_is_ended() -> Outcome {
    let then = "let path = std::env::var(\"OUT_DIR\").unwrap();
    for number in 0.. {
        std::fs::write(format!(\"{path}/{number}\"), vec![1_u8; 20_000_000]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }";
    let project = Project::of(&[("build.rs", &leaves_one(then))])?;
    let refused = project.refused(Bounds {
        folder: Bytes(Bytes::GB / 2),
        ..Bounds::default()
    })?;
    assert!(refused.contains("it wrote more than 500 MB"), "{refused}");
    project.is_gone("pid")
}

/// Break: leave out the limit that the system holds.
#[test]
fn a_build_that_starts_program_after_program_is_ended() -> Outcome {
    let then = "let mut started = 0;
    while Command::new(\"/bin/sleep\").arg(\"600\").spawn().is_ok() {
        started += 1;
        assert!(started < 2000);
        std::fs::write(format!(\"{}/started\", std::env::var(\"TMPDIR\").unwrap()), started.to_string()).unwrap();
    }
    loop {}";
    let project = Project::of(&[("build.rs", &leaves_one(then))])?;
    let refused = project.refused(Bounds {
        time: Duration::from_secs(60),
        processes: 60,
        ..Bounds::default()
    })?;
    assert!(refused.contains("error: it "), "{refused}");
    let started: u32 = project.word("started")?.ok_or("none")?.parse()?;
    assert!(started < 300, "{started}");
    project.is_gone("pid")
}

/// Breaks: let rust-analyzer build the project's build script, or start the compiler that the project names.
#[test]
fn a_project_that_does_not_compile_is_read_as_text() -> Outcome {
    // The toolchain of this repository goes without it.
    let added = Command::new("rustup")
        .args(["component", "add", "rust-analyzer"])
        .output()?;
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );
    let broken = "pub fn told() -> u8 {\n    calls()\n}\nfn calls() -> u8 {\n    \"no number\"\n}\n";
    let names = ("tools/leaves", LEAVES);
    let compiler =
        "[build]\nrustc = \"tools/leaves\"\nrustc-wrapper = \"tools/leaves\"\n";
    let projects: [&[(&str, &str)]; 3] = [
        &[
            (
                "build.rs",
                "fn main() {\n    std::process::Command::new(\"/bin/sh\").arg(\"tools/leaves\").status().unwrap();\n}\n",
            ),
            names,
        ],
        &[(".cargo/config.toml", compiler), names],
        &[
            ("rust-toolchain.toml", "[toolchain]\npath = \"tools\"\n"),
            ("tools/bin/rustc", LEAVES),
            ("tools/bin/cargo", LEAVES),
        ],
    ];
    for files in projects {
        let project = Project::of(&[files, &[("src/lib.rs", broken)]].concat())?;
        project.starts(
            files
                .iter()
                .map(|(file, _)| *file)
                .filter(|file| file.starts_with("tools/")),
        )?;
        let index = project.compiled(Bounds::default())??;
        let index = String::from_utf8(index.written()?)?;
        assert!(
            index.contains(
                "The compiler gave nothing: error: the code does not compile here"
            ),
            "{index}"
        );
        assert!(index.contains("\"name\":\"calls\""), "{index}");
        assert_eq!(project.word("started")?, None, "{files:?}");
    }
    Ok(())
}

/// What stands in for the indexer of scripts: it tries what the real one never does, then writes what it was given.
const INDEXER: &str = r#"const fs = require('fs')
const net = require('net')
const { spawnSync } = require('child_process')
const told = []
const tries = {
  'reads a secret': () => fs.readFileSync('OWN/secret'),
  'writes outside': () => fs.writeFileSync('OWN/written', 'x'),
  'writes to the code': () => fs.writeFileSync('page.js', 'x'),
  'starts a program': () => { if (spawnSync('/usr/bin/true').error) throw 0 },
}
for (const [what, tried] of Object.entries(tries)) {
  try { tried(); told.push(what) } catch {}
}
const words = process.argv
fs.copyFileSync(__dirname + '/page.scip', words[words.length - 2])
const call = net.connect(PORT, '127.0.0.1')
const end = () => { fs.writeFileSync(process.env.TMPDIR + '/told', told.concat('ends').join()); process.exit(0) }
call.on('connect', () => { told.push('calls'); end() })
call.on('error', end)
"#;

/// Breaks: start the indexer of scripts without the fence; or keep it from its own packages or from what it writes.
#[test]
fn the_indexer_of_scripts_reads_the_code_alone() -> Outcome {
    let own = tempfile::tempdir()?;
    let folder = own.path().canonicalize()?;
    fs::write(folder.join("secret"), "a secret")?;
    let listens = TcpListener::bind("127.0.0.1:0")?;
    let port = listens.local_addr()?.port().to_string();
    let package = folder.join("lib/node_modules/scip-typescript");
    fs::create_dir_all(&package)?;
    let script = INDEXER
        .replace("OWN", &folder.to_string_lossy())
        .replace("PORT", &port);
    fs::write(package.join("main.js"), script)?;
    fs::set_permissions(package.join("main.js"), fs::Permissions::from_mode(0o755))?;
    fs::write(package.join("page.scip"), page())?;
    symlink(package.join("main.js"), folder.join("scip-typescript"))?;
    let project = Project::of(&[("page.js", PAGE), ("package.json", "{}\n")])?;
    // A project may lead what is written there elsewhere.
    fs::write(folder.join("kept"), "as it was")?;
    symlink(
        folder.join("kept"),
        project.clone.path().join("co-callers.tsconfig.json"),
    )?;
    let commit = project.clone.path().commit_all("the project");
    let index = folder.join("index.json");
    let path = [folder.as_os_str(), &env::var_os("PATH").unwrap_or_default()]
        .join(OsStr::new(":"));
    let made = Command::new(env!("CARGO_BIN_EXE_co-callers"))
        .args(["compile", "--others"])
        .arg(project.kept()?)
        .arg(commit)
        .arg(&index)
        .current_dir(project.clone.path())
        .env("PATH", path)
        .output()?;
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    let index = fs::read_to_string(index)?;
    assert!(index.contains("\"file\":\"page.js\""), "{index}");
    assert_eq!(project.word("told")?.as_deref(), Some("ends"));
    assert_eq!(fs::read_to_string(folder.join("kept"))?, "as it was");
    Ok(())
}

/// Break: follow a link that the build left where a list belongs.
#[test]
fn a_link_in_the_place_of_a_list_is_not_read() -> Outcome {
    let project = Project::of(&[(
        "Cargo.toml",
        "[package]\nname = \"theirs\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )])?;
    project.compiled(Bounds::default())??;
    let lists = project.kept()?.join("lists");
    let outside = tempfile::tempdir()?;
    for list in fs::read_dir(&lists)? {
        let list = list?.path();
        let to = outside.path().join(list.file_name().ok_or("no name")?);
        fs::rename(&list, &to)?;
        symlink(&to, &list)?;
    }
    let refused = project.refused(Bounds::default())?;
    assert!(refused.contains("no list"), "{refused}");
    assert!(!lists.exists());
    Ok(())
}
