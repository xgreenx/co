//! Each start of a vendor's program begins with the words of the lock that holds the member, and stands in the launcher's
//! record meanwhile.

use std::{
    error::Error,
    ffi::OsStr,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::Arc,
    thread,
};

use co_adapters::{
    Adapter,
    AdapterError,
    Card,
    Guarding,
    Install,
    Vendor,
    codex::HOST,
    program::{
        Locks,
        Program,
    },
};
use co_core::{
    LauncherRecord,
    SharedRecord,
    StartLead,
};
use co_fixtures::{
    Program as _,
    member_name,
};
use tempfile::TempDir;

/// A lock that puts these words in front of each start, with one variable; none where there are no words, and a refusal where
/// it is not laid.
pub(crate) enum Words {
    /// It leads each start.
    Lead(Vec<String>),
    /// It is not laid.
    Unlaid,
}

impl Locks for Words {
    fn lead(&self, _program: &Path) -> Result<StartLead, Box<dyn Error + Send + Sync>> {
        match self {
            Words::Lead(words) if words.is_empty() => Ok(StartLead::default()),
            Words::Lead(words) => Ok(StartLead {
                words: words.clone(),
                vars: vec![("OWN_LOCK".to_owned(), "holds".to_owned())],
            }),
            Words::Unlaid => Err("the lock is not laid".into()),
        }
    }
}

/// The program at `executable` of the launcher in `folder`, where it starts too, and which no lock holds.
pub(crate) fn free(executable: PathBuf, folder: &Path) -> Program {
    led(executable, folder, Words::Lead(Vec::new()))
}

/// The same, its starts led by `words`.
pub(crate) fn led(executable: PathBuf, folder: &Path, words: Words) -> Program {
    let record = SharedRecord::at(folder.to_owned());
    Program::new(
        executable,
        folder.to_owned(),
        Arc::new(words),
        Arc::new(record),
    )
}

/// The lines of a script that answer `--version` as the Codex that its adapter was tried with.
const RELEASE: &str = "case \"$*\" in *--version) echo codex-cli 0.177.4; exit ;; esac\n";

/// Each vendor's CLI in one folder, a script that notes that it ran and answers nothing but its release.
struct Installed {
    root: TempDir,
}

impl Installed {
    fn new() -> Installed {
        let installed = Installed {
            root: TempDir::new().expect("a folder"),
        };
        fs::create_dir_all(installed.home().join(".kimi-code")).expect("the home");
        for (file, script) in [
            (
                "cli",
                format!("#!/bin/sh\npwd -P >> \"$0.ran\"\n{RELEASE}exit 3\n").as_str(),
            ),
            (
                "lead",
                "#!/bin/sh\necho \"$OWN_LOCK $*\" >> \"$0.led\"\nexec \"$@\"\n",
            ),
            (HOST, "#!/bin/sh\n"),
        ] {
            installed.at(file).script(script).expect("a program");
        }
        installed
    }

    fn at(&self, file: &str) -> PathBuf {
        let root = self.root.path().canonicalize().expect("the folder");
        root.join(file)
    }

    fn home(&self) -> PathBuf {
        self.at("launchers/ruby-1/state")
    }

    fn adapter(&self, vendor: Vendor, words: Words) -> Box<dyn Adapter> {
        let folder = self.at("launchers/ruby-1");
        // Only a vendor that serves on this machine reads these; the others ignore them.
        let guard = matches!(vendor, Vendor::Antigravity).then(|| Guarding {
            clear: "unset -m 'SAMPLE_*'".to_owned(),
            ports: 2,
            ask: "/probe/read".to_owned(),
            body: "{}".to_owned(),
            headers: Vec::new(),
        });
        let install = Install {
            program: led(self.at("cli"), &folder, words),
            model: "one".to_owned(),
            folder,
            guard,
        };
        vendor.adapter(install).expect("an adapter")
    }

    fn said(&self, file: &str) -> String {
        fs::read_to_string(self.at(file)).unwrap_or_default()
    }
}

fn card() -> Card {
    Card {
        role: "red-team".to_owned(),
        name: member_name("ruby-1"),
        text: "the card".to_owned(),
    }
}

/// Break: read a non-serving CLI's service table and ignore it. A Codex or Kimi install that carries service
/// settings is refused, since its adapter checks no on-machine service, so the table would be read and do nothing.
#[test]
fn a_non_serving_cli_refuses_a_service_table() {
    for vendor in [Vendor::Codex, Vendor::Kimi] {
        let installed = Installed::new();
        let folder = installed.at("launchers/ruby-1");
        let install = Install {
            program: led(installed.at("cli"), &folder, Words::Lead(Vec::new())),
            model: "one".to_owned(),
            folder,
            guard: Some(Guarding {
                clear: "unset -m 'SAMPLE_*'".to_owned(),
                ports: 2,
                ask: "/probe/read".to_owned(),
                body: "{}".to_owned(),
                headers: Vec::new(),
            }),
        };

        let refused = vendor
            .adapter(install)
            .err()
            .expect("a service table is refused");
        assert!(
            matches!(refused, AdapterError::NoService { vendor: v } if v == vendor),
            "{vendor}: {refused:?}"
        );
    }
}

/// Breaks, each in turn: leave the lock's words, or its variables, out of a turn, a status, a look at the release or a read of the usage; start one
/// of them where co stands; or leave Codex's switches to each start.
#[test]
fn each_start_of_each_vendor_begins_with_the_lock() {
    for vendor in Vendor::ALL {
        let installed = Installed::new();
        let lead = installed.at("lead").display().to_string();
        let adapter = installed.adapter(vendor, Words::Lead(vec![lead.clone()]));
        let home = installed.home();

        adapter.signed_in(&card(), &home).expect_err("no answer");
        adapter.tried(&home).expect("the release");
        adapter
            .usage()
            .read(&home, &adapter.env())
            .expect_err("no answer");

        let turn = adapter
            .program()
            .start(vendor, &["go".to_owned()], &home, &adapter.env())
            .expect("a start");
        let cli = installed.at("cli").display().to_string();
        let led = installed.said("lead.led");
        // Kimi's sign-in is read from its file, and no program is asked. Codex is asked for its release too, and again before
        // its usage.
        let asked = match vendor {
            Vendor::Kimi => 1,
            Vendor::Antigravity => 2,
            Vendor::Codex => 4,
        };
        assert_eq!(led.lines().count(), asked, "{vendor}: {led}");
        let locked = |line: &str| line.starts_with(&format!("holds {cli}"));
        assert!(led.lines().all(locked), "{vendor}: {led}");
        let ran = installed.said("cli.ran");
        assert_eq!(
            ran.lines().count(),
            asked,
            "{vendor}: no start goes past the lock"
        );
        let work = installed.at("launchers/ruby-1");
        assert!(
            ran.lines().all(|at| Path::new(at) == work),
            "{vendor}: {ran}"
        );
        let turn = turn.command().expect("its command");
        assert_eq!(turn.get_program(), lead.as_str(), "{vendor}");
        let words: Vec<&OsStr> = turn.get_args().collect();
        assert_eq!(words[0], cli.as_str(), "{vendor}");
        assert_eq!(words.last(), Some(&OsStr::new("go")), "{vendor}");
        // Codex's own switches stand in each start, one by hand too.
        let standing = " -c project_root_markers=[] ";
        let stands = vendor == Vendor::Codex;
        assert!(
            led.lines().all(|line| line.contains(standing) == stands),
            "{vendor}: {led}"
        );
        let by_hand = words.contains(&OsStr::new("project_root_markers=[]"));
        assert_eq!(by_hand, stands, "{vendor}: {words:?}");
        assert_eq!(turn.get_current_dir(), Some(work.as_path()), "{vendor}");
    }
}

/// Break: start the program without the lock where it is not laid.
#[test]
fn nothing_starts_where_the_lock_is_not_laid() {
    for vendor in Vendor::ALL {
        let installed = Installed::new();
        let adapter = installed.adapter(vendor, Words::Unlaid);
        let home = installed.home();
        let mut refused = vec![
            adapter.usage().read(&home, &adapter.env()).map(drop),
            adapter
                .program()
                .start(vendor, &[], &home, &adapter.env())
                .map(drop),
        ];
        if vendor != Vendor::Kimi {
            refused.push(adapter.signed_in(&card(), &home));
        }
        if vendor == Vendor::Codex {
            refused.push(adapter.tried(&home));
        }
        for refused in refused {
            assert!(
                matches!(refused, Err(AdapterError::Locked { .. })),
                "{vendor}: {refused:?}"
            );
        }
        assert_eq!(installed.said("cli.ran"), "", "{vendor}");
    }
}

/// The server waits for its first request, which comes once the record is written. Breaks: note only the turns, and the next
/// launcher leaves a read of the usage that outlived its own; or leave the note as the read ended.
#[test]
fn a_read_of_the_usage_stands_in_the_record_while_it_runs() {
    let installed = Installed::new();
    let adapter = installed.adapter(Vendor::Codex, Words::Lead(Vec::new()));
    let folder = installed.at("launchers/ruby-1");
    let seen = installed.at("seen");
    let script = format!(
        "#!/bin/sh\n{RELEASE}read -r _\ncat '{}' > '{}'\necho $$ > '{}'\n",
        folder.join(LauncherRecord::FILE).display(),
        seen.display(),
        installed.at("pid").display()
    );
    installed.at("cli").script(&script).expect("the CLI");

    adapter
        .usage()
        .read(&installed.home(), &adapter.env())
        .expect_err("no answer");

    let text = fs::read_to_string(seen).expect("the record meanwhile");
    let record: LauncherRecord = serde_json::from_str(&text).expect("a record");
    let ran = record.harness.expect("the CLI runs").pid.0.to_string();
    assert_eq!(installed.said("pid").trim(), ran);
    assert!(!record.busy, "no turn runs");
    let after = LauncherRecord::read(&folder).expect("the record");
    assert_eq!(after.harness, None);
}

/// The pipe ends once nobody has it open. Break: end the CLI alone, and what it started lives on, in no record.
#[test]
fn a_read_of_the_usage_leaves_nothing_of_the_cli_behind() {
    let installed = Installed::new();
    let adapter = installed.adapter(Vendor::Codex, Words::Lead(Vec::new()));
    let pipe = installed.at("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo runs").success());
    let script = format!(
        "#!/bin/sh\n{RELEASE}exec 3> '{}'\n(sleep 20; echo stayed >&3) > /dev/null &\nread -r _\n",
        pipe.display()
    );
    installed.at("cli").script(&script).expect("the CLI");
    let said = thread::spawn(move || fs::read_to_string(pipe));

    adapter
        .usage()
        .read(&installed.home(), &adapter.env())
        .expect_err("no answer");

    let said = said.join().expect("the reader").expect("the pipe");
    assert_eq!(said, "");
}

/// Break: bind agy to the card's text alone, and a conversation goes on with the tools of an earlier release.
#[test]
fn a_conversation_is_bound_to_what_it_keeps_from_its_start() {
    let installed = Installed::new();
    for vendor in Vendor::ALL {
        let adapter = installed.adapter(vendor, Words::Lead(Vec::new()));
        let binds = adapter.binds(&card()).expect("a text");
        match vendor {
            Vendor::Antigravity => {
                assert!(binds.contains("run_command") && binds.ends_with("the card"));
            }
            Vendor::Codex | Vendor::Kimi => assert_eq!(binds, "the card"),
        }
    }
}

/// Break: read Kimi's settings by their path, and a link there has the launcher read another file.
#[test]
fn a_link_in_the_place_of_kimis_settings_or_above_them_is_refused() {
    use std::os::unix::fs::symlink;
    for above in [false, true] {
        let installed = Installed::new();
        let theirs = installed.at("theirs");
        fs::create_dir(&theirs).expect("a folder");
        fs::write(theirs.join("config.toml"), "[models.one]\n").expect("their file");
        let own = installed.home().join(".kimi-code");
        match above {
            true => {
                fs::remove_dir(&own).expect("the folder goes");
                symlink(&theirs, &own).expect("a link");
            }
            false => symlink(theirs.join("config.toml"), own.join("config.toml"))
                .expect("a link"),
        }
        let adapter = installed.adapter(Vendor::Kimi, Words::Lead(Vec::new()));
        let refused = adapter
            .signed_in(&card(), &installed.home())
            .expect_err("a link is refused");
        assert!(refused.to_string().contains("a link"), "{refused}");
    }
}
