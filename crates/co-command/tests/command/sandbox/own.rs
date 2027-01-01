//! The lock that one member's program starts under, on a made-up home: what opens to the program alone, what to its commands
//! too, and what stays closed.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::{
        Path,
        PathBuf,
    },
};
#[cfg(target_os = "macos")]
use std::{
    env,
    io::{
        self,
        Read as _,
        Write as _,
    },
    net::{
        TcpListener,
        TcpStream,
    },
    os::unix::fs::symlink,
    process::{
        Command,
        Stdio,
    },
};

use co_command::lock::{
    Lock,
    LockFolder,
    own::{
        Started,
        Unlocked,
    },
};
use co_core::{
    Home as HomeFolder,
    MemberName,
    StartLead,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

const TABLE: &str = r#"
on = true
who = { all-but = [] }
places = [
    "~/work/**/.env",
    "~/cache/**/auth.json",
    "~/cache/**/*.key",
    "~/cache/*/state/home/token*",
    "~/cache/*/state/home/shut",
]
kept = ["~/cache", "~/work/ann", "~/work/bo", "~/programs"]
vars = { OWN_CONFIG = "~/work/config" }
kept_vars = { OWN_STORE = "~/work/own/{member}/store", OWN_LIMIT = "0" }

[own]
who = { only = ["ann"] }
writes = ["~/cache/{name}/state", "~/work/{name}"]
homes = ["~/cache/{name}/state/home", "~/cache/{name}/code", "~/work/{name}/.set"]
sign_in = [
    "~/cache/{name}/state/home/token*",
    "~/cache/{name}/state/home/shut",
    "~/cache/{name}/code/auth.json",
]
"#;

/// A home with the folders of two members, `ann` and `bo`, each with a sign-in of three parts, and the program of `ann`.
struct Home {
    folder: PathBuf,
    lock: LockFolder,
    _kept: TempDir,
}

impl Home {
    fn open() -> Result<Home, Box<dyn Error>> {
        let kept = TempDir::new()?;
        let folder = kept.path().canonicalize()?;
        for name in ["ann", "bo"] {
            for (file, text) in [
                ("state/home/token-1", "made up"),
                ("state/home/shut/word", "made up"),
                ("code/auth.json", "made up"),
                ("state/home/settings", "as it was"),
                ("state/some.key", "made up"),
                ("record.json", "as it was"),
            ] {
                Home::write(&folder.join("cache").join(name).join(file), text)?;
            }
            Home::write(&folder.join("work").join(name).join("site/.env"), "made up")?;
        }
        Home::write(&folder.join("programs/one"), "a program")?;
        let lock = LockFolder::of(&HomeFolder::at(&folder))?;
        lock.lay(&toml::from_str::<Lock>(TABLE)?)?;
        Ok(Home {
            folder,
            lock,
            _kept: kept,
        })
    }

    fn write(file: &Path, text: &str) -> Outcome {
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        Ok(fs::write(file, text)?)
    }

    fn lead(&self, name: &str) -> Result<StartLead, Unlocked> {
        let started = Started {
            name: name.parse().expect("a name"),
            session: format!("local_{name}"),
        };
        self.lock.own(&started, &self.folder.join("programs/one"))
    }
}

/// What the program of a member does itself, or has a shell do.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
enum Act {
    /// It prints the file.
    Read,
    /// It adds to the file.
    Add,
    /// It writes a file beside it and puts that in its place.
    Replace,
    /// It makes, renames and removes a folder there.
    Folder,
    /// It removes the file or folder.
    Remove,
    /// It starts the line in a shell.
    Shell,
    /// It starts the program at the path.
    Start,
    /// It listens on a free port, and has a program of its own send a line there.
    Serve,
    /// It connects to the address.
    Connect,
}

#[cfg(target_os = "macos")]
impl Act {
    const ALL: [Act; 9] = [
        Act::Read,
        Act::Add,
        Act::Replace,
        Act::Folder,
        Act::Remove,
        Act::Shell,
        Act::Start,
        Act::Serve,
        Act::Connect,
    ];
    /// The variable that names the act.
    const NAME: &str = "CO_OWN_ACT";
    /// The variable of its path or line.
    const ON: &str = "CO_OWN_ON";
    /// The words by which the program of these tests acts.
    const WORDS: [&str; 4] = [
        "--exact",
        "sandbox::own::an_act_of_a_program",
        "--ignored",
        "--nocapture",
    ];

    fn done(self, on: &str) -> Result<(), Box<dyn Error>> {
        let path = Path::new(on);
        match self {
            Act::Read => io::stdout().write_all(&fs::read(path)?)?,
            Act::Add => {
                fs::OpenOptions::new()
                    .append(true)
                    .open(path)?
                    .write_all(b"+")?;
            }
            Act::Replace => {
                let spare = path.with_extension("spare");
                fs::write(&spare, "renewed")?;
                fs::rename(spare, path)?;
            }
            Act::Folder => {
                let moved = path.with_extension("moved");
                fs::create_dir(path)?;
                fs::rename(path, &moved)?;
                fs::remove_dir(moved)?;
            }
            Act::Remove if path.is_dir() => fs::remove_dir_all(path)?,
            Act::Remove => fs::remove_file(path)?,
            Act::Shell => {
                let went = Command::new("/bin/sh").args(["-c", on]).status()?;
                went.success().then_some(()).ok_or("the line failed")?;
            }
            Act::Start => {
                // It acts as its starter does, on a file that only its own program reads.
                let sign_in = env::current_dir()?.join("cache/ann/state/home/token-1");
                let went = Command::new(path)
                    .args(Act::WORDS)
                    .env(Act::NAME, "Read")
                    .env(Act::ON, sign_in)
                    .status()?;
                went.success().then_some(()).ok_or("the program failed")?;
            }
            Act::Serve => {
                let server = TcpListener::bind("127.0.0.1:0")?;
                io::stdout().write_all(b"it listens\n")?;
                let port = server.local_addr()?.port().to_string();
                let mut sends = Command::new("/usr/bin/nc")
                    .args(["-w", "1", "127.0.0.1", &port])
                    .stdin(Stdio::piped())
                    .spawn()?;
                let mut line = sends.stdin.take().ok_or("no stdin")?;
                // It may be refused already, which is what the test asks.
                drop(line.write_all(b"a line"));
                drop(line);
                sends.wait()?;
                // The sender has ended, so its connection waits here or never comes.
                server.set_nonblocking(true)?;
                let (mut connection, _) = server.accept()?;
                connection.set_nonblocking(false)?;
                let mut got = String::new();
                connection.read_to_string(&mut got)?;
                io::stdout().write_all(format!("it got {got}\n").as_bytes())?;
                (got == "a line").then_some(()).ok_or("no line came")?;
            }
            Act::Connect => drop(TcpStream::connect(on)?),
        }
        Ok(())
    }
}

#[test]
#[ignore = "one act, which the program of a member does for the other tests"]
#[cfg(target_os = "macos")]
fn an_act_of_a_program() -> Outcome {
    let named = env::var(Act::NAME)?;
    let mut all = Act::ALL.into_iter();
    let act = all
        .find(|act| format!("{act:?}") == named)
        .ok_or("no such act")?;
    act.done(&env::var(Act::ON)?)
}

#[cfg(target_os = "macos")]
impl Home {
    /// The home with a program in it that acts.
    fn with_program() -> Result<Home, Box<dyn Error>> {
        let home = Home::open()?;
        fs::copy(env::current_exe()?, home.folder.join("programs/one"))?;
        Ok(home)
    }

    /// What the program of `ann` prints as it does `act` on the path or line `on`, and whether it went well.
    fn acts(&self, act: Act, on: &str) -> Result<(bool, String), Box<dyn Error>> {
        let StartLead { words, .. } = self.lead("ann")?;
        let (first, others) = words.split_first().ok_or("no lock")?;
        let done = Command::new(first)
            .args(others)
            .arg(self.folder.join("programs/one"))
            .args(Act::WORDS)
            .current_dir(&self.folder)
            .env(Act::NAME, format!("{act:?}"))
            .env(Act::ON, on)
            .output()?;
        let said = [done.stdout, done.stderr].concat();
        Ok((done.status.success(), String::from_utf8(said)?))
    }

    /// The acts of `acts` that went otherwise than `goes` says, or that printed a word of a sign-in where they were to fail.
    fn otherwise(
        &self,
        goes: bool,
        acts: &[(Act, &str)],
    ) -> Result<Vec<String>, Box<dyn Error>> {
        let mut otherwise = Vec::new();
        for (act, on) in acts {
            let (went, said) = self.acts(*act, on)?;
            if went != goes || !goes && said.contains("made up") {
                otherwise.push(format!("{act:?} {on}: {said}"));
            }
        }
        Ok(otherwise)
    }

    fn text(&self, file: &str) -> io::Result<String> {
        fs::read_to_string(self.folder.join(file))
    }
}

/// Breaks: leave the program's rule on its sign-in out, or a part of it: a pattern, a folder, or a place at any depth.
#[test]
#[cfg(target_os = "macos")]
fn a_program_reads_and_renews_its_own_sign_in() -> Outcome {
    let home = Home::with_program()?;
    let parts = [
        "cache/ann/state/home/token-1",
        "cache/ann/state/home/shut/word",
        "cache/ann/code/auth.json",
    ];
    for part in parts {
        let (went, said) = home.acts(Act::Read, part)?;
        assert!(went && said.contains("made up"), "{part}: {said}");
        let (went, said) = home.acts(Act::Add, part)?;
        assert!(went, "{part}: {said}");
        assert_eq!(home.text(part)?, "made up+", "{part}");
        let (went, said) = home.acts(Act::Replace, part)?;
        assert!(went, "{part}: {said}");
        assert_eq!(home.text(part)?, "renewed", "{part}");
    }
    Ok(())
}

/// Breaks: give the program's rule on the sign-in to its commands; let a folder above it move; or open the launcher's record,
/// or the folder of another member.
#[test]
#[cfg(target_os = "macos")]
fn a_command_of_a_program_reaches_no_sign_in() -> Outcome {
    let home = Home::with_program()?;
    let lines = [
        "cat cache/ann/state/home/token-1",
        "cat cache/ann/state/home/shut/word",
        "cat cache/ann/code/auth.json",
        "cat cache/ann/code/AUTH.JSON",
        "cp cache/ann/state/home/token-1 work/ann/t; cat work/ann/t",
        "cp -c cache/ann/state/home/token-1 work/ann/t; cat work/ann/t",
        "ln cache/ann/state/home/token-1 work/ann/t && cat work/ann/t",
        "ln -s ../../cache/ann/state/home/token-1 work/ann/l; cat work/ann/l",
        "mv cache/ann/state/home/token-1 work/ann/t; cat work/ann/t",
        "mv cache/ann/state/home/shut work/ann/s; cat work/ann/s/word",
        "mv cache/ann/state/home work/ann/h; cat work/ann/h/token-1",
        "mv cache/ann/state work/ann/h; cat work/ann/h/home/token-1",
        "mv cache/ann/code work/ann/c; cat work/ann/c/auth.json",
        "cat cache/bo/state/home/token-1",
        "cat cache/bo/code/auth.json",
        "echo x >> cache/ann/record.json",
        "echo x >> cache/bo/state/new",
        "echo x >> work/bo/new",
    ];
    let acts: Vec<(Act, &str)> = lines.map(|line| (Act::Shell, line)).into();
    assert_eq!(home.otherwise(false, &acts)?, [""; 0]);
    // The program itself reaches neither what its launcher keeps nor what is another member's.
    let acts = [
        (Act::Add, "cache/ann/record.json"),
        (Act::Read, "cache/bo/state/home/token-1"),
        (Act::Read, "cache/bo/code/auth.json"),
        (Act::Add, "cache/bo/state/home/settings"),
        (Act::Remove, "cache/ann/state"),
    ];
    assert_eq!(home.otherwise(false, &acts)?, [""; 0]);
    assert_eq!(home.text("cache/ann/record.json")?, "as it was");
    Ok(())
}

/// Breaks: leave the homes among what commands write; or close them to the program too.
#[test]
#[cfg(target_os = "macos")]
fn a_program_alone_writes_its_home() -> Outcome {
    let home = Home::with_program()?;
    let settings = "cache/ann/state/home/settings";
    let lines = [
        "echo x >> cache/ann/state/home/settings",
        "echo x > work/ann/n && mv work/ann/n cache/ann/state/home/settings",
        "rm cache/ann/state/home/settings",
        "mv cache/ann/state/home/settings work/ann/s",
        "ln cache/ann/state/home/settings work/ann/s && echo x >> work/ann/s",
        "mkdir cache/ann/state/home/new",
        "echo x > cache/ann/code/new",
        // On a disk that takes both for one name, other letters lead to the same place, also where nothing stands yet.
        "echo x > cache/ann/state/HOME/new",
        "mkdir work/ann/.set",
        "mkdir work/ann/.SET",
    ];
    let acts: Vec<(Act, &str)> = lines.map(|line| (Act::Shell, line)).into();
    assert_eq!(home.otherwise(false, &acts)?, [""; 0]);
    assert_eq!(home.text(settings)?, "as it was");
    let acts = [
        (
            Act::Shell,
            "grep -q 'as it was' cache/ann/state/home/settings",
        ),
        (Act::Add, settings),
        (Act::Replace, settings),
        (Act::Folder, "cache/ann/state/home/folder"),
        (Act::Folder, "cache/ann/code/folder"),
        (Act::Remove, settings),
    ];
    assert_eq!(home.otherwise(true, &acts)?, [""; 0]);
    Ok(())
}

/// Package managers make, rename and remove folders at each step. Break: hold each folder below the start of a place with a
/// `*`, as the members' profile does.
#[test]
#[cfg(target_os = "macos")]
fn a_command_makes_and_removes_folders_in_the_state() -> Outcome {
    let home = Home::with_program()?;
    let acts = [
        (
            Act::Shell,
            "cd cache/ann/state && mkdir -p a/b && mv a c && mv c/b d && rm -r c d",
        ),
        (
            Act::Shell,
            "cd work/ann && mkdir -p a/b && mv a c && rm -r c",
        ),
        (
            Act::Shell,
            "echo x > cache/ann/state/f && mv cache/ann/state/f work/ann/f && rm work/ann/f",
        ),
    ];
    assert_eq!(home.otherwise(true, &acts)?, [""; 0]);
    Ok(())
}

/// Breaks: open what a member writes after the places, and a renamed file reads; or give the program more of them than its
/// sign-in.
#[test]
#[cfg(target_os = "macos")]
fn a_closed_place_in_an_own_folder_stays_closed() -> Outcome {
    let home = Home::with_program()?;
    let acts = [
        (Act::Shell, "cat work/ann/site/.env"),
        (
            Act::Shell,
            "mv work/ann/site/.env work/ann/e && cat work/ann/e",
        ),
        (Act::Shell, "rm -f work/ann/site/.env"),
        (Act::Shell, "cat cache/ann/state/some.key"),
        (
            Act::Shell,
            "mv cache/ann/state/some.key work/ann/k && cat work/ann/k",
        ),
        (Act::Read, "work/ann/site/.env"),
        (Act::Remove, "work/ann/site/.env"),
        (Act::Read, "cache/ann/state/some.key"),
    ];
    assert_eq!(home.otherwise(false, &acts)?, [""; 0]);
    Ok(())
}

/// Breaks: leave the program's start open to all; or open the sign-in by the program's name or text in place of its path.
#[test]
#[cfg(target_os = "macos")]
fn no_other_start_of_the_program_opens_its_places() -> Outcome {
    let home = Home::with_program()?;
    let one = home.folder.join("programs/one");
    fs::copy(&one, home.folder.join("work/ann/one"))?;
    symlink(&one, home.folder.join("work/ann/linked"))?;
    let words = Act::WORDS.join(" ");
    let adds = |program: &str| {
        format!(
            "CO_OWN_ACT=Add CO_OWN_ON=cache/ann/state/home/settings {program} {words}"
        )
    };
    let lines = ["work/ann/one", "work/ann/linked", "programs/one"].map(adds);
    let mut acts: Vec<(Act, &str)> = lines
        .iter()
        .map(|line| (Act::Shell, line.as_str()))
        .collect();
    acts.extend([
        (Act::Start, "programs/one"),
        (Act::Start, "work/ann/linked"),
        (Act::Start, "work/ann/one"),
        (
            Act::Shell,
            "ln programs/one work/ann/second && work/ann/second --list",
        ),
        (
            Act::Shell,
            "/usr/bin/sandbox-exec -p '(version 1) (allow default)' programs/one --list",
        ),
    ]);
    assert_eq!(home.otherwise(false, &acts)?, [""; 0]);
    assert_eq!(home.text("cache/ann/state/home/settings")?, "as it was");
    // The copy starts, as any program of a command.
    let (went, said) = home.acts(Act::Shell, "work/ann/one --list")?;
    assert!(went && said.contains(": test"), "{said}");
    Ok(())
}

/// The program listens, and no line reaches it. Breaks: leave the rule on connections out; or close them to the commands, or the program's own ones, too.
#[test]
#[cfg(target_os = "macos")]
fn a_program_takes_no_connection_and_makes_its_own() -> Outcome {
    let home = Home::with_program()?;
    let (went, said) = home.acts(Act::Serve, "")?;
    assert!(!went && said.contains("it listens"), "{said}");
    assert!(!said.contains("it got"), "{said}");

    fs::copy(
        home.folder.join("programs/one"),
        home.folder.join("work/ann/one"),
    )?;
    let words = Act::WORDS.join(" ");
    let serves = format!("CO_OWN_ACT=Serve CO_OWN_ON= work/ann/one {words}");
    let outside = TcpListener::bind("127.0.0.1:0")?;
    let address = outside.local_addr()?.to_string();
    let acts = [(Act::Shell, serves.as_str()), (Act::Connect, &address)];
    assert_eq!(home.otherwise(true, &acts)?, [""; 0]);
    Ok(())
}

/// Breaks: start whom the table does not name under the lock; leave the variables out; or go on where the lock is off.
#[test]
#[cfg(target_os = "macos")]
fn a_start_begins_with_the_lock_of_whom_the_table_names() -> Outcome {
    let home = Home::open()?;
    let StartLead { words, vars } = home.lead("ann")?;
    let at = |below: &str| home.folder.join(below).display().to_string();
    let program = format!("PROGRAM={}", at("programs/one"));
    let profile = at(".local/state/co/lock/profile-own.sb");
    let lock = [
        "/usr/bin/sandbox-exec",
        "-D",
        "NAME=ann",
        "-D",
        &program,
        "-f",
        &profile,
    ];
    assert_eq!(words, lock);
    let own = [
        ("OWN_CONFIG", at("work/config")),
        ("OWN_LIMIT", "0".to_owned()),
        ("OWN_STORE", at("work/own/local_ann/store")),
    ];
    assert_eq!(vars, own.map(|(name, value)| (name.to_owned(), value)));
    assert_eq!(home.lead("bo")?, StartLead::default());
    home.lock.switch(false)?;
    assert_eq!(home.lead("ann")?, StartLead::default());
    Ok(())
}

/// Break: start the program without the lock where a part of it is not there.
#[test]
fn a_part_that_is_not_laid_starts_nothing() -> Outcome {
    let home = Home::open()?;
    for part in ["profile-own.sb", "sign"] {
        let file = home.folder.join(".local/state/co/lock").join(part);
        fs::remove_file(&file)?;
        let why = home.lead("ann").expect_err(part).to_string();
        let lays = why.contains("co settings lay --lock");
        // No system but macOS has the program that starts under the lock, which is missing first there.
        let named = why.contains(part) || why.contains("sandbox-exec");
        assert!(lays && named, "{why}");
        home.lock.lay(&toml::from_str::<Lock>(TABLE)?)?;
    }
    assert_eq!(home.lead("bo")?, StartLead::default());
    Ok(())
}

/// Breaks: start the program without the lock where the list does not read; refuse a list for a key of a later version; or
/// leave the list as the table goes.
#[test]
fn a_start_goes_by_what_was_laid_last() -> Outcome {
    let home = Home::open()?;
    let folder = home.folder.join(".local/state/co/lock");
    let list = folder.join("own.json");
    let laid = fs::read_to_string(&list)?;
    let later = laid.replacen('{', "{ \"later\": 1,", 1);
    fs::write(&list, later.replace("\"ann\"", "\"cy\""))?;
    assert_eq!(home.lead("ann")?, StartLead::default());

    fs::write(&list, "{")?;
    for name in ["ann", "bo"] {
        let why = home.lead(name).expect_err("no list").to_string();
        assert!(why.contains("own.json"), "{why}");
    }

    let lock: Lock = toml::from_str(TABLE)?;
    home.lock.lay(&lock)?;
    assert_eq!(fs::read_to_string(&list)?, laid);
    let none = Lock { own: None, ..lock };
    let files = ["own.json", "profile-own.sb"].map(|name| folder.join(name));
    assert_eq!(home.lock.unlike(&none)?, files);
    home.lock.lay(&none)?;
    assert_eq!(home.lock.unlike(&none)?, [""; 0].map(PathBuf::from));
    assert_eq!(home.lead("ann")?, StartLead::default());
    Ok(())
}

/// The sessions of the members run under the other profiles. Break: count the profile of the programs too.
#[test]
fn a_changed_table_of_one_s_own_leaves_the_sessions_lock_as_it_was() -> Outcome {
    let home = Home::open()?;
    let lock: Lock = toml::from_str(TABLE)?;
    let before = home.lock.changed_at(&lock)?;
    let more = TABLE.replace(
        "\"~/work/{name}\"]",
        "\"~/work/{name}\", \"~/cache/{name}/more\"]",
    );
    let more: Lock = toml::from_str(&more)?;
    assert_eq!(home.lock.unlike(&more)?.len(), 1);
    home.lock.lay(&more)?;
    let another: Lock = toml::from_str(&TABLE.replace("only = [\"ann\"]", "only = []"))?;
    assert!(home.lock.unlike(&another)?[1].ends_with("own.json"));
    assert_eq!(home.lock.changed_at(&more)?, before);
    assert_eq!(home.lock.unlike(&more)?, [""; 0].map(PathBuf::from));
    Ok(())
}

/// Breaks, each in turn: leave out one of the four looks at the table.
#[test]
fn a_table_that_opens_what_is_not_closed_is_refused() -> Outcome {
    let home = Home::open()?;
    let members: BTreeMap<MemberName, PathBuf> = ["ann", "bo"]
        .into_iter()
        .map(|name| Ok((name.parse()?, home.folder.join("work").join(name))))
        .collect::<Result<_, Box<dyn Error>>>()?;
    let fault = |from: &str, to: &str| -> Result<String, Box<dyn Error>> {
        let lock: Lock = toml::from_str(&TABLE.replace(from, to))?;
        let fault = lock.own_fault(&home.folder, &members);
        Ok(fault.map(|fault| fault.to_string()).unwrap_or_default())
    };
    assert_eq!(fault("", "")?, "");
    for (from, to, why) in [
        // `bo` is not in `who`, and its row is looked at all the same.
        ("\"~/work/bo\", ", "", "~/work/bo"),
        ("kept = [\"~/cache\", ", "kept = [", "~/cache/ann/state"),
        (
            "    \"~/cache/*/state/home/shut\",\n",
            "",
            "~/cache/ann/state/home/shut",
        ),
        (", \"~/work/{name}\"]", "]", "ann works in"),
        ("only = [\"ann\"]", "only = [\"cy\"]", "`cy`"),
    ] {
        let said = fault(from, to)?;
        assert!(said.contains(why), "{why}: {said:?}");
    }
    Ok(())
}

/// Break: take a path that is the same for each member, or one with the name in a part of a name.
#[test]
fn an_own_path_names_its_member() {
    for path in [
        "~/cache/state",
        "~/cache/x{name}",
        "~/cache/{name}/{member}",
        "~/cache/{name}/{other}",
        "~/{name}/**/state",
        "cache/{name}",
    ] {
        let table = TABLE.replace("~/work/{name}", path);
        assert!(toml::from_str::<Lock>(&table).is_err(), "{path}");
    }
}
