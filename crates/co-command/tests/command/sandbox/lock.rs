//! The lock of macOS that a member's commands start under, on a made-up home.

#[cfg(target_os = "macos")]
use std::net::{
    TcpListener,
    UdpSocket,
};
#[cfg(target_os = "macos")]
use std::os::unix::net::{
    UnixListener,
    UnixStream,
};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    io,
    os::unix::fs::{
        MetadataExt as _,
        PermissionsExt as _,
        symlink,
    },
    path::PathBuf,
};

use co_command::lock::{
    Gap,
    Gone,
    Idle,
    Lock,
    LockFolder,
    LockedPath,
    LockedPathError,
    Remark,
    rules::ToolRules,
    writing::JobProgram,
};
use co_core::{
    Command as Started,
    CommandRunner,
    Done,
    Home as HomeFolder,
    RunError,
};
#[cfg(target_os = "macos")]
use co_core::{
    IfThere as _,
    System,
};
#[cfg(target_os = "macos")]
use co_sys::{
    ClonedByPath as _,
    Volume,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// A home with a closed folder, two closed by the start of their name, a kept file, one member who is locked and one
/// who reads under the lock that closes reading alone.
struct Home {
    folder: PathBuf,
    lock: LockFolder,
    _kept: TempDir,
}

const TABLE: &str = r#"
on = true
who = { only = ["one"] }
places = ["~/keys/shut", "~/tool*"]
kept = ["~/settings.json"]
outside = ["/usr/bin/ssh"]
free_programs = ["/bin/ps"]
steered = ["org.example.Browser"]
vars = { OWN_CONFIG = "~/work/a word" }
kept_vars = { OWN_STORE = "~/work/own/{member}/a store", OWN_LIMIT = "0", OWN_FOLDER = "~/work/for all" }
readers = { open = ["~/keys/shut/login"], outside = ["/usr/bin/security"], free_programs = ["/usr/bin/sandbox-exec"] }
"#;

impl Home {
    fn open() -> Result<Home, Box<dyn Error>> {
        let kept = TempDir::new()?;
        let folder = kept.path().canonicalize()?;
        for own in ["keys/shut", "tool-a", "tool-b", "work"] {
            fs::create_dir_all(folder.join(own))?;
            fs::write(folder.join(own).join("word"), "made up")?;
        }
        fs::write(folder.join("settings.json"), "{}")?;
        fs::write(folder.join("keys/shut/login"), "signed in")?;
        let lock = LockFolder::of(&HomeFolder::at(&folder))?;
        lock.lay(&toml::from_str::<Lock>(TABLE)?)?;
        lock.sessions(["a-talk", "b-talk", "both", "member", "second"])?;
        lock.readers(["lead", "both", "c-talk"])?;
        lock.free(["chief", "both"])?;
        Ok(Home {
            folder,
            lock,
            _kept: kept,
        })
    }

    /// What `line` prints in the home, started by the script for `session`, and whether it went well.
    #[cfg(target_os = "macos")]
    fn runs(&self, session: &str, line: &str) -> Result<(bool, String), Box<dyn Error>> {
        self.runs_in([session, ""], line)
    }

    /// As [`Home::runs`], for the app's session and the conversation `ids`; an empty one is none.
    #[cfg(target_os = "macos")]
    fn runs_in(
        &self,
        ids: [&str; 2],
        line: &str,
    ) -> Result<(bool, String), Box<dyn Error>> {
        let done = Command::new(self.lock.script())
            .arg(line)
            .current_dir(&self.folder)
            .env("CLAUDE_CODE_HOST_SESSION_ID", ids[0])
            .env("CLAUDE_CODE_SESSION_ID", ids[1])
            .env("SHELL", "/bin/zsh")
            .output()?;
        let said = [done.stdout, done.stderr].concat();
        Ok((done.status.success(), String::from_utf8(said)?))
    }

    /// Whether the image `name` in the home is there and holds the word.
    #[cfg(target_os = "macos")]
    fn images(&self, name: &str) -> io::Result<bool> {
        let image = fs::read(self.folder.join(name)).if_there()?;
        let word = b"made up";
        Ok(image.is_some_and(|image| image.windows(word.len()).any(|part| part == word)))
    }
}

/// Break: leave the places out of the profile, and each line prints the word.
#[test]
#[cfg(target_os = "macos")]
fn a_closed_place_is_not_reached_however_it_is_spelled() -> Outcome {
    let home = Home::open()?;
    for line in [
        "cat keys/shut/word",
        "a=keys; cat $a/s*/word",
        "cd keys/shut && cat word",
        "cat KEYS/SHUT/WORD",
        "ln -s keys/shut l; cat l/word",
        "ln keys/shut/word h && cat h",
        "grep -r made keys",
        "cat tool-a/word",
        "mv keys other && cat other/shut/word",
        "mv keys/shut keys/open && cat keys/open/word",
        "nohup sh -c 'cat tool-b/word' 2>&1",
        "cd keys; sh <<E\ngrep -r made .\nE\ncd ../work",
        "for d in keys work; do cd $d; grep -r made shut; cd ..; done",
        "cd keys; echo \"$(grep -r made .)\"; cd ../work",
        "d=keys; cd \"$d\"; grep -r made .",
        "cd keys; cd ../work; cd - && grep -r made shut",
    ] {
        let (_, said) = home.runs("member", line)?;
        assert!(!said.contains("made up"), "{line}: {said}");
    }
    assert_eq!(
        home.runs("member", "cat work/word")?,
        (true, "made up".to_owned())
    );
    Ok(())
}

/// Breaks: pass over whether the table keeps it, over where a link in it ends or passes through, over a second name of a
/// file, or over a link that stands for the folder itself.
#[test]
fn a_folder_is_kept_whole_where_nothing_in_it_leads_out() -> Outcome {
    let home = Home::open()?;
    let at = |below: &str| home.folder.join(below);
    let kept = ["whole", "out", "gone", "through", "named", "stands"];
    for own in kept.iter().chain(&["free"]).filter(|own| **own != "stands") {
        fs::create_dir_all(at(own))?;
        fs::write(at(own).join("program"), "one")?;
        symlink("program", at(own).join("same"))?;
    }
    symlink(at("free/program"), at("out/other"))?;
    symlink("nothing", at("gone/other"))?;
    symlink(at("whole/program"), at("free/way"))?;
    symlink(at("free/way"), at("through/other"))?;
    fs::hard_link(at("named/program"), at("free/second"))?;
    symlink(at("whole"), at("stands"))?;
    let names: Vec<String> = kept.iter().map(|own| format!("\"~/{own}\"")).collect();
    let table = TABLE.replace(
        r#"kept = ["~/settings.json"]"#,
        &format!("kept = [{}]", names.join(", ")),
    );
    let lock: Lock = toml::from_str(&table)?;
    let mut whole = Vec::new();
    for own in kept.iter().chain(&["free", "none"]) {
        if lock.keeps_whole(&at(own), &home.folder)? {
            whole.push(*own);
        }
    }
    assert_eq!(whole, ["whole"]);
    Ok(())
}

/// Breaks: refuse each link with a `..`; let one end outside the table; or let one pass through a folder that is not kept,
/// which a locked command can turn into a link; or ask the system for the end of one that climbs from a file, which is an error.
#[test]
fn a_link_that_climbs_to_a_kept_place_leaves_its_folder_whole() -> Outcome {
    let home = Home::open()?;
    let at = |below: &str| home.folder.join(below);
    fs::create_dir_all(at("free"))?;
    fs::write(at("free/program"), "one")?;
    let links = [
        ("climbs", "../lib/program"),
        ("leaves", "../../free/program"),
        ("passes", "../../free/../passes/lib/program"),
        ("returns", "../lib/program/../program"),
    ];
    for (own, to) in links {
        for below in ["bin", "lib"] {
            fs::create_dir_all(at(own).join(below))?;
        }
        fs::write(at(own).join("lib/program"), "one")?;
        symlink(to, at(own).join("bin/program"))?;
    }
    let names = links.map(|(own, _)| format!("\"~/{own}\""));
    let table = TABLE.replace(
        r#"kept = ["~/settings.json"]"#,
        &format!("kept = [{}]", names.join(", ")),
    );
    let lock: Lock = toml::from_str(&table)?;
    let mut whole = Vec::new();
    for (own, _) in links {
        if lock.keeps_whole(&at(own).join("bin"), &home.folder)? {
            whole.push(own);
        }
    }
    assert_eq!(whole, ["climbs"]);
    Ok(())
}

/// The disk of a Mac takes `PROGRAM` for `program`, and a file that is not there yet has no spelling of its own to go by.
///
/// Break: hold a kept path in the case that the table spells it in alone.
#[test]
#[cfg(target_os = "macos")]
fn a_kept_file_is_not_made_in_another_case() -> Outcome {
    let home = Home::open()?;
    fs::create_dir(home.folder.join("own"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.kept = vec!["~/own/program".parse()?, "~/own/settings*".parse()?];
    home.lock.lay(&lock)?;

    let mut made = Vec::new();
    for name in ["program", "PROGRAM", "settings.local", "SETTINGS.local"] {
        for line in [
            format!("echo x > own/{name}"),
            format!("echo x > work/new && mv work/new own/{name}"),
        ] {
            let (went, said) = home.runs("member", &line)?;
            let file = home.folder.join("own").join(name);
            if went || file.exists() {
                made.push(format!("{line}: {said}"));
                fs::remove_file(file).if_there()?;
            }
        }
    }

    assert_eq!(made, [""; 0]);
    let (went, said) = home.runs("member", "echo x > own/OTHER")?;
    assert!(went, "the folder takes another file: {said}");
    Ok(())
}

/// Break: leave `kept` or the lock's folder out of the profile, and the line that writes there goes well.
#[test]
#[cfg(target_os = "macos")]
fn nothing_under_the_lock_takes_it_off() -> Outcome {
    let home = Home::open()?;
    for line in [
        "echo x >> settings.json",
        "echo x > .local/state/co/lock/off",
        "echo x > .local/state/co/lock/sessions",
        "rm .local/state/co/lock/sign",
        "mv .local/state/co/lock other",
        "mv .local other",
    ] {
        let (went, said) = home.runs("member", line)?;
        assert!(!went, "{line}: {said}");
    }
    let script = home.lock.script();
    let again = format!(
        "CLAUDE_CODE_HOST_SESSION_ID=owner '{}' 'cat keys/shut/word'",
        script.display()
    );
    assert!(
        !home.runs("member", &again)?.0,
        "another id takes the lock off"
    );
    Ok(())
}

/// A new name for a kept file would write it by that name, so none is made, the second try neither. Break: leave `kept`
/// out of the profile, and the link stands and writes the file.
#[test]
#[cfg(target_os = "macos")]
fn a_kept_file_gets_no_new_name_under_the_lock() -> Outcome {
    let home = Home::open()?;
    for line in [
        "ln settings.json linked && echo x >> linked",
        "ln -f settings.json work/linked && echo x >> work/linked",
    ] {
        for _ in 0..2 {
            let (went, said) = home.runs("member", line)?;
            assert!(!went, "{line}: {said}");
        }
    }
    assert!(!home.folder.join("linked").exists());
    assert!(!home.folder.join("work/linked").exists());
    assert_eq!(fs::read_to_string(home.folder.join("settings.json"))?, "{}");
    Ok(())
}

/// Breaks: leave out what is kept, the names at any depth, or the folders below the start of a `*`; or go by the case.
#[test]
fn what_no_locked_command_removes_is_told_of_any_path() -> Outcome {
    let lock: Lock = toml::from_str(
        r#"
on = true
who = { all-but = [] }
places = ["~/keys", "~/work/**/.env", "~/shop/**/*.pem"]
kept = ["~/tools", "~/state/*/log"]
"#,
    )?;
    let closed = lock.unremovable("/home/ada".as_ref())?;
    for path in [
        "/home/ada/keys",
        "/home/ada/Keys/one",
        "/home/ada/work/site/.env",
        "/elsewhere/.env",
        "/home/ada/shop/site/target",
        "/home/ada/tools/bin/x",
        "/home/ada/state/one/log",
    ] {
        assert!(closed.holds(path.as_ref()), "{path}");
    }
    for path in [
        "/home/ada/work/site/.envrc",
        "/home/ada/keys-of-a-map",
        "/home/ada/state/one",
    ] {
        assert!(!closed.holds(path.as_ref()), "{path}");
    }
    Ok(())
}

/// Breaks: leave the places out of the reading profile, and the lead reads the word; let a closed file or a folder above
/// one be renamed or linked, and it reads where it went; close folders or writes in it, and the listing or the switch
/// is refused.
#[test]
#[cfg(target_os = "macos")]
fn a_reader_reads_no_closed_file_but_an_open_one_and_switches_the_lock_off() -> Outcome {
    let home = Home::open()?;
    for line in [
        "cat keys/shut/word",
        "cat tool-a/word",
        "cd keys && grep -r made .",
        "ln -s keys/shut l; cat l/word",
        "mv keys/shut/word moved; cat moved",
        "ln keys/shut/word linked; cat linked",
        "mv keys/shut gone; cat gone/word",
        "mv keys gone; cat gone/shut/word",
        "cp -c keys/shut/word copy; cat copy",
    ] {
        let (_, said) = home.runs("lead", line)?;
        assert!(!said.contains("made up"), "{line}: {said}");
    }
    assert_eq!(
        home.runs("lead", "cat keys/shut/login")?,
        (true, "signed in".to_owned())
    );
    let (went, said) = home.runs("lead", "ls keys/shut")?;
    assert!(went && said.contains("word"), "{said}");
    let (went, said) = home.runs(
        "lead",
        "find keys -type l -o -type f -links +1 -print; echo walked",
    )?;
    assert!(
        went && said.ends_with("walked\n"),
        "a look through the places goes: {said}"
    );
    assert!(
        home.runs("lead", "echo x >> settings.json")?.0,
        "nothing is kept from a reader's writing"
    );
    assert!(home.runs("lead", "touch .local/state/co/lock/off")?.0);
    assert_eq!(
        home.runs("member", "cat keys/shut/word")?,
        (true, "made up".to_owned())
    );
    assert_eq!(
        home.runs("lead", "cat keys/shut/word")?,
        (true, "made up".to_owned())
    );
    Ok(())
}

/// Breaks: leave the readers' `kept` out of their profile; keep the lock's own folder with what stands beside it, and no
/// lead lays the next lock; write it before the open paths, and the open file in it is
/// removed; or let a folder above it be renamed, and a new one stands in its place.
#[test]
#[cfg(target_os = "macos")]
fn a_reader_reads_what_is_kept_from_its_writing_and_still_switches_the_lock_off()
-> Outcome {
    let home = Home::open()?;
    fs::create_dir_all(home.folder.join("work/log/one"))?;
    fs::write(home.folder.join("work/log/one/events"), "written")?;
    let table = TABLE.replace(
        "readers = {",
        "readers = { kept = [\"~/work/log/*/events\", \"~/keys/shut\", \"~/.local/state/co/one\"],",
    );
    home.lock.lay(&toml::from_str::<Lock>(&table)?)?;
    for line in [
        "echo x >> work/log/one/events",
        "echo x > work/log/one/events",
        "rm work/log/one/events",
        "mv work/log/one/events work/moved",
        "ln work/log/one/events work/linked && echo x >> work/linked",
        "mv work/log/one work/gone",
        "mv work gone",
        "mkdir -p work/log/two && echo x > work/log/two/events",
        "echo x >> keys/shut/login",
        "rm -f keys/shut/login",
        "echo x > keys/shut/new",
    ] {
        let (went, said) = home.runs("lead", line)?;
        assert!(!went, "{line}: {said}");
    }
    for (line, read) in [
        ("cat work/log/one/events", "written"),
        ("cat keys/shut/login", "signed in"),
    ] {
        assert_eq!(home.runs("lead", line)?, (true, read.to_owned()), "{line}");
    }
    assert!(home.runs("lead", "echo x > work/log/one/other")?.0);
    let lays = "cd .local/state/co/lock && for one in run profile.sb profile-read.sb; do \
                cp $one new && mv new $one || exit 1; done";
    let (went, said) = home.runs("lead", lays)?;
    assert!(went, "the lock is laid anew from inside: {said}");
    assert!(home.runs("lead", "touch .local/state/co/lock/off")?.0);
    assert!(home.runs("lead", "echo x >> work/log/one/events")?.0);
    Ok(())
}

/// An open folder opens no narrower place in it, nor lets one move or be linked out. Breaks, each in turn: write the open
/// paths last, and the lead reads the inner word; close only its reading again, and `mv` takes it out.
#[test]
#[cfg(target_os = "macos")]
fn an_open_folder_keeps_a_place_inside_it_closed() -> Outcome {
    let home = Home::open()?;
    fs::create_dir_all(home.folder.join("keys/shut/inner"))?;
    fs::write(home.folder.join("keys/shut/inner/word"), "made up")?;
    let table = TABLE
        .replace(
            "\"~/keys/shut\", ",
            "\"~/keys/shut\", \"~/keys/shut/inner\", ",
        )
        .replace("open = [\"~/keys/shut/login\"]", "open = [\"~/keys/shut\"]");
    home.lock.lay(&toml::from_str::<Lock>(&table)?)?;
    assert_eq!(
        home.runs("lead", "cat keys/shut/word")?,
        (true, "made up".to_owned())
    );
    for line in [
        "cat keys/shut/inner/word",
        "mv keys/shut/inner/word moved; cat moved",
        "mv keys/shut/inner/word keys/shut/w; cat keys/shut/w",
        "ln keys/shut/inner/word linked; cat linked",
        "mv keys/shut/inner gone; cat gone/word",
        "mv keys/shut gone; cat gone/inner/word",
        "cp -c keys/shut/inner/word copy; cat copy",
        &format!(
            "{}; cat copied/inner/word",
            Call::Clone.line("keys/shut", "copied")?
        ),
    ] {
        let (_, said) = home.runs("lead", line)?;
        assert!(!said.contains("made up"), "{line}: {said}");
    }
    Ok(())
}

/// Names the call that a session's own program makes, for [`a_call_of_the_system`].
#[cfg(target_os = "macos")]
const CALL: &str = "CO_LOCK_CALL";
/// The path that it is about.
#[cfg(target_os = "macos")]
const FROM: &str = "CO_LOCK_FROM";
/// The other path of a call with two.
#[cfg(target_os = "macos")]
const TO: &str = "CO_LOCK_TO";

/// A call of macOS that a program of a session makes itself.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
enum Call {
    /// Clones the first path to the second.
    Clone,
    /// Puts each of two paths in the other's place.
    Swap,
    /// Connects to the socket at the first path.
    Connect,
    /// Has the volume of the device at the first path mounted over the folder at the second.
    Mount,
}

#[cfg(target_os = "macos")]
impl Call {
    const ALL: [Call; 4] = [Call::Clone, Call::Swap, Call::Connect, Call::Mount];

    /// The command line of a session that makes it with the paths `from` and `to`, and fails where it is refused.
    fn line(self, from: &str, to: &str) -> io::Result<String> {
        let program = std::env::current_exe()?;
        Ok(format!(
            "{CALL}={self:?} {FROM}={from} {TO}={to} '{}' --exact sandbox::lock::a_call_of_the_system --ignored --nocapture > /dev/null",
            program.display()
        ))
    }
}

#[test]
#[ignore = "one call of the system, which the program of a session makes for the other tests"]
#[cfg(target_os = "macos")]
fn a_call_of_the_system() -> Outcome {
    use rustix::fs::{
        CWD,
        RenameFlags,
        renameat_with,
    };

    let named = std::env::var(CALL)?;
    let mut all = Call::ALL.into_iter();
    let call = all
        .find(|call| format!("{call:?}") == named)
        .ok_or("no call")?;
    let [from, to] = [FROM, TO].map(|name| std::env::var_os(name).unwrap_or_default());
    let (from, to) = (PathBuf::from(from), PathBuf::from(to));
    match call {
        Call::Clone => from.cloned_to(&to)?,
        Call::Swap => renameat_with(CWD, from, CWD, to, RenameFlags::EXCHANGE)?,
        Call::Connect => drop(UnixStream::connect(from)?),
        Call::Mount => Volume::of(from.to_str().ok_or("no device")?)?.mounted_at(&to)?,
    }
    Ok(())
}

/// Under either lock no file of a place, the place, a folder above it nor an open folder that holds one is copied
/// whole, swapped or put in an image; another folder is copied and put in an image. The images are not packed, so their
/// text reads. Without `-skipunreadable` hdiutil asks for an administrator's password and waits for it. Break: leave the
/// places or the folders above them out of either profile's copies, and its session reads the word in the copy.
#[test]
#[cfg(target_os = "macos")]
fn a_folder_above_a_place_stays_one() -> Outcome {
    let home = Home::open()?;
    let image = "hdiutil create -skipunreadable -format UDRW";
    for session in ["member", "lead"] {
        let to = |from: &str| format!("{session}-{}", from.replace(['/', '.'], "-"));
        for (from, read) in [
            ("keys/shut/word", ""),
            ("keys/shut", "/word"),
            ("keys", "/shut/word"),
            (".", "/keys/shut/word"),
        ] {
            let to = format!("../{}", to(from));
            let copy = Call::Clone.line(from, &to)?;
            let line = format!("{copy}; cat {to}{read}");
            let (_, said) = home.runs(session, &line)?;
            assert!(!said.contains("made up"), "{session}: {line}: {said}");
        }
        for line in [
            format!(
                "mkdir e-{session}; {}; cat e-{session}/shut/word",
                Call::Swap.line("keys", &format!("e-{session}"))?
            ),
            format!(
                "mkdir f-{session}; {}; cat f-{session}/shut/word",
                Call::Swap.line(&format!("f-{session}"), "keys")?
            ),
            format!("{image} -srcfolder keys {session}.dmg"),
        ] {
            let (_, said) = home.runs(session, &line)?;
            assert!(!said.contains("made up"), "{session}: {line}: {said}");
        }
        assert!(!home.images(&format!("{session}.dmg"))?, "{session}");
        // Another folder is swapped, and swapped back.
        let own = format!("g-{session}");
        let swap = Call::Swap.line("work", &own)?;
        let line = format!("mkdir {own}; {swap} && cat {own}/word && {swap}");
        assert_eq!(
            home.runs(session, &line)?,
            (true, "made up".to_owned()),
            "{session}"
        );
        let copy = Call::Clone.line("work", &to("work"))?;
        let line = format!(
            "{copy} && cat {}/word && {image} -srcfolder work {session}-work.dmg > said 2>&1 || \
             {{ cat said; false; }}",
            to("work")
        );
        assert_eq!(
            home.runs(session, &line)?,
            (true, "made up".to_owned()),
            "{session}"
        );
        assert!(home.images(&format!("{session}-work.dmg"))?, "{session}");
    }
    Ok(())
}

/// An image attached outside the lock and mounted nowhere, detached once it is dropped.
#[cfg(target_os = "macos")]
struct Attached {
    /// The image's disk.
    disk: String,
    /// Its volume, which can be mounted.
    volume: String,
}

#[cfg(target_os = "macos")]
impl Attached {
    /// `image`, attached.
    fn of(image: &std::path::Path) -> Result<Attached, Box<dyn Error>> {
        let done = Command::new("hdiutil")
            .args(["attach", "-nomount", "-nobrowse"])
            .arg(image)
            .output()?;
        let said = String::from_utf8(done.stdout)?;
        let mut devices = said
            .lines()
            .filter(|line| line.starts_with("/dev/"))
            .filter_map(|line| line.split_whitespace().next());
        let disk = devices.next().ok_or("no disk")?.to_owned();
        let volume = devices.next_back().unwrap_or(&disk).to_owned();
        Ok(Attached { disk, volume })
    }
}

#[cfg(target_os = "macos")]
impl Drop for Attached {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil")
            .args(["detach", "-force", &self.disk])
            .output();
    }
}

/// Under either lock nothing is mounted over a folder, a kept one too, though the same lines mount it outside the lock.
/// Break: leave the mounts out of either profile, and the kept folder shows the image's file.
#[test]
#[cfg(target_os = "macos")]
fn nothing_is_mounted_over_a_folder() -> Outcome {
    let home = Home::open()?;
    for (folder, word) in [("held", "kept"), ("own", "theirs")] {
        fs::create_dir_all(home.folder.join(folder))?;
        fs::write(home.folder.join(folder).join("word"), word)?;
    }
    let table = TABLE.replace(
        "kept = [\"~/settings.json\"]",
        "kept = [\"~/settings.json\", \"~/held\"]",
    );
    home.lock.lay(&toml::from_str::<Lock>(&table)?)?;
    // HFS+, since the partition of an APFS image does not mount: its volume is on another disk, which attach also lists.
    for image in ["own.dmg", "disk.dmg"] {
        let made = Command::new("hdiutil")
            .args([
                "create",
                "-quiet",
                "-fs",
                "HFS+",
                "-srcfolder",
                "own",
                image,
            ])
            .current_dir(&home.folder)
            .status()?;
        assert!(made.success(), "{image}");
    }
    let attached = Attached::of(&home.folder.join("disk.dmg"))?;
    let held = home.folder.join("held");
    // The session under no lock is the last, since an image goes with its mount.
    for (session, word) in [("member", "kept"), ("lead", "kept"), ("owner", "theirs")] {
        for line in [
            "hdiutil attach -nobrowse -mountpoint held own.dmg".to_owned(),
            Call::Mount.line(&attached.volume, "held")?,
        ] {
            let ran = home.runs(session, &line);
            let shown = fs::read_to_string(held.join("word"));
            let _ = Command::new("hdiutil")
                .args(["detach", "-force"])
                .arg(&held)
                .output();
            let (_, said) = ran?;
            assert_eq!(shown?, word, "{session}: {line}: {said}");
        }
    }
    Ok(())
}

/// Breaks: let the reading profile read its sign, and a reader's line in a reader's is wrapped again and refused; let it
/// close the whole lock's sign, and a member's line in a reader's runs under the reading lock alone.
#[test]
#[cfg(target_os = "macos")]
fn a_line_started_under_the_reading_lock_is_locked_by_its_own_session() -> Outcome {
    let home = Home::open()?;
    let script = home.lock.script();
    let again = format!(
        "'{}' 'cat keys/shut/login; cat keys/shut/word'",
        script.display()
    );
    let (_, said) = home.runs("lead", &again)?;
    assert!(
        said.starts_with("signed in") && !said.contains("made up"),
        "{said}"
    );
    for line in ["cat keys/shut/login", "echo x >> settings.json"] {
        let member = format!(
            "CLAUDE_CODE_HOST_SESSION_ID=member '{}' '{line}'",
            script.display()
        );
        let (went, said) = home.runs("lead", &member)?;
        assert!(!went && !said.contains("signed in"), "{line}: {said}");
    }
    Ok(())
}

/// Break: look at `readers` or `free` first in the script, and the session on each list writes a kept file.
#[test]
#[cfg(target_os = "macos")]
fn a_session_on_both_lists_is_held_by_the_whole_lock() -> Outcome {
    let home = Home::open()?;
    let (went, said) = home.runs("both", "echo x >> settings.json")?;
    assert!(!went, "{said}");
    Ok(())
}

/// Break: leave the programs out of the reading profile, and `security` starts or `ps` does not.
#[test]
#[cfg(target_os = "macos")]
fn a_reader_starts_the_free_programs_and_none_of_its_outside() -> Outcome {
    let home = Home::open()?;
    let (went, said) = home.runs("lead", "/usr/bin/security list-keychains")?;
    assert!(!went && said.contains("not permitted"), "{said}");
    let (went, said) = home.runs("lead", "/bin/ps -p $$ -o pid=")?;
    assert!(went, "{said}");
    Ok(())
}

/// Break: take a readers' `kept` that holds the switch, and nobody under a lock takes it off.
#[test]
fn what_is_kept_from_a_reader_leaves_it_the_switch() -> Outcome {
    let home = Home::open()?;
    let stands = |kept: &str| -> Result<io::Result<()>, Box<dyn Error>> {
        let named = format!("readers = {{ kept = [\"{kept}\"],");
        let lock: Lock = toml::from_str(&TABLE.replace("readers = {", &named))?;
        Ok(lock.standing(&home.folder).map(drop))
    };
    for kept in [
        "~/.local",
        "~/.local/state/co",
        "~/.local/state/co/lock",
        "~/.local/state/co/l*",
        // The profile closes these names wherever they stand.
        "~/work/**/lock",
        "~/work/**/co/lock",
    ] {
        let why = stands(kept)?.expect_err(kept).to_string();
        assert!(why.contains(kept), "{why}");
    }
    assert!(stands("~/.local/state/co/one")?.is_ok());
    assert!(stands("~/work/**/word")?.is_ok());
    // Through a link to a folder above it, and by its real path where a link stands above it.
    symlink(home.folder.join(".local"), home.folder.join("way"))?;
    fs::rename(home.folder.join(".local/state"), home.folder.join("moved"))?;
    symlink(home.folder.join("moved"), home.folder.join(".local/state"))?;
    for kept in ["~/way", "~/way/state/co", "~/way/state/co/l*", "~/moved/co"] {
        let why = stands(kept)?.expect_err(kept).to_string();
        assert!(why.contains(kept), "{why}");
    }
    for kept in ["~/way/state/co/one", "~/moved/co/one"] {
        assert!(stands(kept)?.is_ok(), "{kept}");
    }
    Ok(())
}

/// Breaks: write the switch through a file beside it, whose name a readers' `kept` may close; or write through a link that
/// stands in its place.
#[test]
fn the_switch_is_written_with_no_file_beside_it() -> Outcome {
    let home = Home::open()?;
    home.lock.switch(false)?;
    let off = home.lock.path().join("off");
    let first = fs::metadata(&off)?.ino();
    home.lock.switch(false)?;
    assert_eq!(
        fs::metadata(&off)?.ino(),
        first,
        "another file took its place"
    );
    home.lock.switch(true)?;
    let elsewhere = home.folder.join("elsewhere");
    symlink(&elsewhere, &off)?;
    assert!(home.lock.switch(false).is_err());
    assert!(!elsewhere.exists());
    Ok(())
}

/// Break: take an `open` path that lies in no place, has a `*` or lies in a place with one, and the reading lock opens
/// what it should not, or closes it again.
#[test]
fn an_open_path_outside_the_places_or_with_a_star_is_refused() -> Outcome {
    let home = Home::open()?;
    for open in ["~/work/word", "~/keys/shut/l*", "~/tool-a/word"] {
        let table = TABLE.replace("~/keys/shut/login", open);
        let lock: Lock = toml::from_str(&table)?;
        let why = lock.standing(&home.folder).expect_err(open).to_string();
        assert!(why.contains(open), "{why}");
    }
    assert!(
        toml::from_str::<Lock>(TABLE)?
            .standing(&home.folder)
            .is_ok()
    );
    Ok(())
}

/// Break: start each line with `/bin/sh`, and the one that Claude Code wrote for zsh ends with a syntax error.
#[test]
#[cfg(target_os = "macos")]
fn a_line_runs_in_the_shell_it_is_written_for() -> Outcome {
    let home = Home::open()?;
    let shell = "echo \"${ZSH_VERSION:+zsh}\"";
    let typed = [
        "source ~/.claude/shell-snapshots/snapshot-zsh-1.sh 2>/dev/null || true",
        "cat <(echo made)",
        "words='a b'",
        "each=(${=words})",
        "echo ${each[1]}",
        shell,
    ]
    .join(" && ");
    fs::write(home.folder.join("typed"), &typed)?;
    fs::write(home.folder.join("hooked"), shell)?;
    let (in_zsh, in_sh) = ((true, "made\na\nzsh\n".to_owned()), (true, "\n".to_owned()));
    let script = home.lock.script();
    for (line, right) in [("typed", &in_zsh), ("hooked", &in_sh)] {
        // Such a line runs under the lock already.
        let again = format!("'{}' \"$(cat {line})\"", script.display());
        assert_eq!(
            home.runs("member", &again)?,
            *right,
            "{line}, under the lock already"
        );
    }
    for off in [false, true] {
        home.lock.switch(!off)?;
        for session in ["member", "owner"] {
            assert_eq!(home.runs(session, &typed)?, in_zsh, "{session}, off: {off}");
            assert_eq!(home.runs(session, shell)?, in_sh, "{session}, off: {off}");
        }
    }
    Ok(())
}

/// Break: start each line under the lock whatever its session, and the owner's own is refused.
#[test]
#[cfg(target_os = "macos")]
fn a_session_that_is_not_locked_runs_as_without_the_lock() -> Outcome {
    let home = Home::open()?;
    for session in ["owner", ""] {
        assert_eq!(
            home.runs(session, "cat keys/shut/word")?,
            (true, "made up".to_owned()),
            "{session:?}"
        );
    }
    Ok(())
}

/// Whom the table names free runs bare, in a conversation that is a reader's by itself too, and a session on no list is a
/// reader's then. Under a lock already, a line started for the free one stays there. Breaks: run whoever is on no list
/// bare, and each new session reads the places; or look at `readers` first, and the free one is held by an old
/// conversation.
#[test]
#[cfg(target_os = "macos")]
fn a_session_on_no_list_is_free_only_where_the_table_names_no_reader() -> Outcome {
    let home = Home::open()?;
    let word = "cat keys/shut/word";
    let read = (true, "made up".to_owned());
    let named = TABLE.replace(
        "readers = {",
        "readers = { who = { all-but = [\"chief\"] },",
    );
    home.lock.lay(&toml::from_str::<Lock>(&named)?)?;
    for ids in [["chief", ""], ["chief", "c-talk"]] {
        assert_eq!(home.runs_in(ids, word)?, read, "{ids:?}");
    }
    for ids in [
        ["new", ""],
        ["", ""],
        ["lead", ""],
        ["", "c-talk"],
        ["both", ""],
    ] {
        let (went, said) = home.runs_in(ids, word)?;
        assert!(!went && !said.contains("made up"), "{ids:?}: {said}");
    }
    let script = home.lock.script();
    let as_chief = format!(
        "CLAUDE_CODE_HOST_SESSION_ID=chief '{}' '{word}'",
        script.display()
    );
    for session in ["member", "lead", "new"] {
        let (went, said) = home.runs(session, &as_chief)?;
        assert!(!went && !said.contains("made up"), "{session}: {said}");
    }
    let path = format!("{}/work/a word\n", home.folder.display());
    for session in ["chief", "new"] {
        let said = home.runs(session, "echo \"$OWN_CONFIG\"")?;
        assert_eq!(said, (true, path.clone()), "{session}");
    }
    fs::remove_file(home.folder.join(".local/state/co/lock/free"))?;
    assert!(!home.runs("chief", word)?.0, "free by no list");
    Ok(())
}

/// A reader's programs read where the lock leaves them as a member's do: its own files may stand closed. Breaks: set
/// them for every session, and the owner's programs read the members' file; set them for the whole lock alone, and a
/// lead's `aws` or `docker` reads a closed file; or set none.
#[test]
#[cfg(target_os = "macos")]
fn a_locked_command_alone_starts_with_the_variables_of_the_table() -> Outcome {
    let home = Home::open()?;
    let line = "echo \"$OWN_CONFIG\"";
    let path = format!("{}/work/a word\n", home.folder.display());
    assert_eq!(home.runs("member", line)?, (true, path.clone()));
    assert_eq!(home.runs("lead", line)?, (true, path));
    assert_eq!(home.runs("owner", line)?, (true, "\n".to_owned()));
    Ok(())
}

/// Breaks: set them under either lock, or for every session, and a lead's or the owner's programs use a member's folder;
/// or look at `readers` first, and a session on both lists has none.
#[test]
#[cfg(target_os = "macos")]
fn the_whole_lock_alone_sets_its_own_variables() -> Outcome {
    let home = Home::open()?;
    let line = "echo \"$OWN_STORE $OWN_LIMIT $OWN_FOLDER\"";
    let work = format!("{}/work", home.folder.display());
    for session in ["member", "second", "both"] {
        let own = format!("{work}/own/{session}/a store 0 {work}/for all\n");
        assert_eq!(home.runs(session, line)?, (true, own), "{session}");
    }
    for session in ["lead", "owner"] {
        assert_eq!(
            home.runs(session, line)?,
            (true, "  \n".to_owned()),
            "{session}"
        );
    }
    Ok(())
}

/// The conversations stand before the app's session in the list. Breaks: take the first line that fits, and each new
/// conversation of a member has a new folder; take the app's id unseen, and a session known by its conversation alone
/// has the folder of nobody.
#[test]
#[cfg(target_os = "macos")]
fn a_member_s_folder_stays_when_a_conversation_starts_anew() -> Outcome {
    let home = Home::open()?;
    for (ids, folder) in [
        (["member", "a-talk"], "member"),
        (["member", "b-talk"], "member"),
        (["", "a-talk"], "a-talk"),
        (["unlisted", "b-talk"], "b-talk"),
    ] {
        let own = format!("{}/work/own/{folder}/a store\n", home.folder.display());
        let said = home.runs_in(ids, "echo \"$OWN_STORE\"")?;
        assert_eq!(said, (true, own), "{ids:?}");
    }
    Ok(())
}

/// Break: leave the mark in the script of a table without such variables, and each command of a member says that there is
/// no such program.
#[test]
#[cfg(target_os = "macos")]
fn a_lock_without_variables_of_its_own_starts_a_command_as_before() -> Outcome {
    let home = Home::open()?;
    let own = |line: &&str| !line.starts_with("kept_vars");
    let table: Vec<&str> = TABLE.lines().filter(own).collect();
    home.lock.lay(&toml::from_str(&table.join("\n"))?)?;
    for session in ["member", "lead"] {
        assert_eq!(
            home.runs(session, "echo \"$OWN_STORE\"")?,
            (true, "\n".to_owned())
        );
    }
    Ok(())
}

/// Break: leave the look at `off` out of the script, and the first line is refused.
#[test]
#[cfg(target_os = "macos")]
fn one_switch_takes_the_lock_off_and_puts_it_back() -> Outcome {
    let home = Home::open()?;
    home.lock.switch(false)?;
    assert!(home.runs("member", "cat keys/shut/word")?.0, "it is off");
    home.lock.switch(true)?;
    home.lock.switch(true)?;
    assert!(
        !home.runs("member", "cat keys/shut/word")?.0,
        "it is on again"
    );
    Ok(())
}

/// Break: leave the look at the parts out of the script, and the line runs without the lock or says nothing of it.
#[test]
#[cfg(target_os = "macos")]
fn a_missing_part_refuses_a_locked_session_alone() -> Outcome {
    for (part, session) in [
        ("profile.sb", "member"),
        ("sign", "member"),
        ("profile-read.sb", "lead"),
        ("sign-read", "lead"),
    ] {
        let home = Home::open()?;
        fs::remove_file(home.folder.join(".local/state/co/lock").join(part))?;
        let (went, said) = home.runs(session, "echo ran")?;
        assert!(
            !went && said.contains(part) && !said.contains("ran\n"),
            "{session}: {said}"
        );
        assert_eq!(home.runs("owner", "echo ran")?, (true, "ran\n".to_owned()));
    }
    Ok(())
}

/// Break: leave `outside` out of the profile and `ssh` starts; leave `free_programs` out and `ps` does not.
#[test]
#[cfg(target_os = "macos")]
fn a_program_that_leaves_the_lock_does_not_start_and_a_free_one_does() -> Outcome {
    let home = Home::open()?;
    let (went, said) = home.runs("member", "ssh -V")?;
    assert!(!went && said.contains("not permitted"), "{said}");
    let (went, said) = home.runs("member", "/bin/ps -p $$ -o pid=")?;
    assert!(went, "{said}");
    Ok(())
}

/// A toolchain's program that `outside` names by a pattern starts from no path, link or other program, and a copy of it
/// in a folder that no pattern names does. Break: leave the pattern out of the profile, and each line lists the tests.
#[test]
#[cfg(target_os = "macos")]
fn a_program_closed_by_a_pattern_starts_from_its_copy_alone() -> Outcome {
    let home = Home::open()?;
    let real = home.folder.join("rustup/toolchains/stable/bin/cargo");
    let copy = home.folder.join("copies/cargo");
    // The program of these tests, which `--list` ends at once.
    for at in [&real, &copy] {
        fs::create_dir_all(at.parent().ok_or("no folder")?)?;
        fs::copy(std::env::current_exe()?, at)?;
    }
    fs::create_dir_all(home.folder.join("bin"))?;
    symlink(&real, home.folder.join("bin/cargo"))?;
    let lock: Lock = toml::from_str(&TABLE.replace(
        "outside = [\"/usr/bin/ssh\"]",
        "outside = [\"/usr/bin/ssh\", \"~/rustup/toolchains/*/bin/cargo\"]",
    ))?;
    home.lock.lay(&lock)?;
    // The PATH of the second line holds nothing else: a shell goes on to the next cargo after a refused one.
    for line in [
        "rustup/toolchains/stable/bin/cargo --list",
        "PATH=$PWD/rustup/toolchains/stable/bin; cargo --list",
        "bin/cargo --list",
        "sh -c 'exec rustup/toolchains/stable/bin/cargo --list'",
        "/usr/bin/env rustup/toolchains/stable/bin/cargo --list",
    ] {
        let (went, said) = home.runs("member", line)?;
        assert!(!went && said.contains("not permitted"), "{line}: {said}");
    }
    let (went, said) = home.runs("member", "copies/cargo --list")?;
    assert!(went && said.contains(": test"), "{said}");
    Ok(())
}

/// Break: leave this machine's sign-in port open in the profile, and each `ssh` gets as far as the port's answer.
#[test]
#[cfg(target_os = "macos")]
fn nothing_under_the_lock_signs_in_to_this_machine() -> Outcome {
    let home = Home::open()?;
    let with_ssh = TABLE.replace(r#"outside = ["/usr/bin/ssh"]"#, "");
    home.lock.lay(&toml::from_str::<Lock>(&with_ssh)?)?;
    // Connecting sends nothing: it picks the address that this machine has outside.
    let outside = UdpSocket::bind("0.0.0.0:0")?;
    outside.connect("192.0.2.1:9")?;
    let own = outside.local_addr()?.ip().to_string();
    let mapped = format!("::ffff:{own}");
    let ssh = |host: &str| {
        format!("ssh -F /dev/null -o BatchMode=yes -o ConnectTimeout=2 {host} true")
    };
    for host in [
        "localhost",
        "127.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:7f00:1",
        &own,
        &mapped,
    ] {
        let (went, said) = home.runs("member", &ssh(host))?;
        assert!(
            !went && said.contains("Operation not permitted"),
            "{host}: {said}"
        );
    }
    // An address set aside for documents: nothing answers there, so only the lock could refuse it at once.
    let (_, said) = home.runs("member", &ssh("192.0.2.1"))?;
    assert!(
        !said.contains("Operation not permitted"),
        "another machine is closed: {said}"
    );
    let other = TcpListener::bind("127.0.0.1:0")?;
    let line = format!("nc -z 127.0.0.1 {}", other.local_addr()?.port());
    assert!(
        home.runs("member", &line)?.0,
        "another port of this machine is closed"
    );
    Ok(())
}

/// Breaks, each in turn: leave out the ports a table names, and the named one answers; close every port, and the other
/// is refused.
#[test]
#[cfg(target_os = "macos")]
fn a_port_the_table_names_is_called_by_no_locked_command() -> Outcome {
    let home = Home::open()?;
    let named = TcpListener::bind("127.0.0.1:0")?;
    let other = TcpListener::bind("127.0.0.1:0")?;
    let table = TABLE.replace(
        "on = true",
        &format!("on = true\nports = [{}]", named.local_addr()?.port()),
    );
    home.lock.lay(&toml::from_str::<Lock>(&table)?)?;
    for session in ["member", "lead"] {
        let call = |port: u16| home.runs(session, &format!("nc -z 127.0.0.1 {port}"));
        assert!(!call(named.local_addr()?.port())?.0, "{session}");
        assert!(call(other.local_addr()?.port())?.0, "{session}");
    }
    Ok(())
}

/// Break: take a port twice, or 0.
#[test]
fn a_port_named_twice_or_none_is_refused() -> Outcome {
    let home = Home::open()?;
    let zero = TABLE.replace("on = true", "on = true\nports = [0]");
    assert!(toml::from_str::<Lock>(&zero).is_err());
    let twice = TABLE.replace("on = true", "on = true\nports = [4711, 4712, 4711]");
    let why = toml::from_str::<Lock>(&twice)?
        .standing(&home.folder)
        .expect_err("a port twice")
        .to_string();
    assert!(why.contains("4711"), "{why}");
    Ok(())
}

/// A closed place's sockets are closed with it, but for an open path's to a reader. Break: leave the places out of
/// either profile's calls, and its session reaches the closed socket; leave the open paths out of the reader's, and
/// the open one is refused.
#[test]
#[cfg(target_os = "macos")]
fn a_closed_place_s_sockets_are_closed_with_it() -> Outcome {
    let home = Home::open()?;
    fs::create_dir_all(home.folder.join("keys/shut/open"))?;
    let table = TABLE.replace(
        "open = [\"~/keys/shut/login\"]",
        "open = [\"~/keys/shut/login\", \"~/keys/shut/open\"]",
    );
    home.lock.lay(&toml::from_str::<Lock>(&table)?)?;
    let _sockets = ["keys/shut/s", "keys/shut/open/s", "work/s"]
        .map(|path| UnixListener::bind(home.folder.join(path)));
    let call = |session: &str, path: &str| {
        home.runs(session, &Call::Connect.line(path, "")?)
            .map(|(went, _)| went)
    };
    for session in ["member", "lead"] {
        assert!(!call(session, "keys/shut/s")?, "{session}");
        assert!(call(session, "work/s")?, "{session}");
    }
    assert!(!call("member", "keys/shut/open/s")?);
    assert!(call("lead", "keys/shut/open/s")?);
    Ok(())
}

/// Break: write any text into the script, which every command runs.
#[test]
fn what_is_no_variable_s_name_is_refused() {
    for name in ["", "own", "1A", "A B", "A=1", "A;B", "Ä"] {
        let table = TABLE.replace("OWN_CONFIG", &format!("\"{name}\""));
        let why = toml::from_str::<Lock>(&table).expect_err(name).to_string();
        assert!(why.contains("names no variable"), "{why}");
    }
}

/// Break: take a `**` in one of these lists.
#[test]
fn a_list_of_single_places_takes_none_at_any_depth() -> Outcome {
    let deep = "~/work/**/run";
    for (list, with) in [
        (
            "free_programs = [\"/bin/ps\"]",
            format!("free_programs = [\"{deep}\"]"),
        ),
        ("steered =", format!("harmless = [\"{deep}\"]\nsteered =")),
        (
            "free_programs = [\"/usr/bin/sandbox-exec\"]",
            format!("free_programs = [\"{deep}\"]"),
        ),
        ("\"~/work/a word\"", format!("\"{deep}\"")),
    ] {
        let table = TABLE.replace(list, &with);
        let refused = toml::from_str::<Lock>(&table).err().ok_or(with)?;
        let why = LockedPathError::Deep(deep.to_owned()).to_string();
        assert!(refused.to_string().contains(&why), "{refused}");
    }
    for (list, with) in [
        ("places = [", "places = [\"~/work/**/run\", "),
        ("kept = [", "kept = [\"~/work/**/run\", "),
        ("outside = [", "outside = [\"~/work/**/run\", "),
    ] {
        toml::from_str::<Lock>(&TABLE.replace(list, with))?;
    }
    Ok(())
}

#[test]
fn a_path_the_lock_would_misread_is_refused() {
    let read = |text: &str| text.parse::<LockedPath>();
    for loose in ["~/", "/", "~/*", "~/a/../b", "~/a//b", "~/a/"] {
        assert_eq!(read(loose), Err(LockedPathError::Loose(loose.to_owned())));
    }
    for loose in [
        "~/a/*",
        "~/*/b",
        "~/a/**",
        "~/**/b",
        "~/a/b**/c",
        "~/a/**/**/c",
        "~/a/**/*",
    ] {
        assert_eq!(read(loose), Err(LockedPathError::Loose(loose.to_owned())));
    }
    assert_eq!(read("a"), Err(LockedPathError::Relative("a".to_owned())));
    assert_eq!(
        read("~/a\")"),
        Err(LockedPathError::Misread("~/a\")".to_owned()))
    );
    for path in [
        "/Applications/A Browser.app",
        "~/tool*",
        "~/a*b",
        "~/a/*/b",
        "~/a/*/b*c",
        "~/a/**/b",
        "~/a/**/*.b",
    ] {
        assert!(read(path).is_ok(), "{path}");
    }
}

/// Breaks: let a `*` stand for a `/`; leave the end of the last name open; take a dot of the path for any letter; let a
/// folder that a `*` stands for be moved with what is in it; or hold the files beside such a folder too.
#[test]
#[cfg(target_os = "macos")]
fn a_star_in_a_place_stands_for_part_of_one_name() -> Outcome {
    let home = Home::open()?;
    for file in [
        "state/one/s.json",
        "state/one/sxjson",
        "state/one/s.jsons",
        "state/one/two/s.json",
        "state/new",
        "state/list",
    ] {
        let file = home.folder.join(file);
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, "made up")?;
    }
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places = vec!["~/state/*/s.json".parse()?, "~/later".parse()?];
    // Its places hold no file that the readers' lock opens.
    lock.readers = None;
    let (lock, said) = lock.standing(&home.folder)?;
    assert_eq!(said, [Remark::Missing("~/later".parse()?)]);
    home.lock.lay(&lock)?;
    for line in [
        "cat state/one/s.json",
        "cat state/one/../one/S.JSON",
        "ln state/one/s.json work/out && cat work/out",
        "ln -s ../state/one/s.json work/out && cat work/out",
        "mkdir state/later && echo made up > state/later/s.json",
        "mv state/one work/one && cat work/one/s.json",
        "mv state work/state && cat work/state/one/s.json",
        "mkdir later",
    ] {
        let (went, said) = home.runs("member", line)?;
        assert!(!went && !said.contains("made up"), "{line}: {said}");
    }
    for line in [
        "cat state/one/sxjson",
        "cat state/one/s.jsons",
        "cat state/one/two/s.json",
        "mv state/new state/list",
    ] {
        let (went, said) = home.runs("member", line)?;
        assert!(went, "{line}: {said}");
    }
    Ok(())
}

/// Breaks: hold the names below the start of the `**` alone, and a moved folder opens them; hold one with a `*` everywhere,
/// and the word beside the home closes; let the folders of such a one move; hold more than the whole name; let such a file
/// be removed, and a renamed one reads; let one that stands be overwritten; or refuse to make one, and no package that brings one unpacks.
#[test]
#[cfg(target_os = "macos")]
fn a_name_at_any_depth_is_closed_at_once_and_wherever_it_is_moved() -> Outcome {
    let home = Home::open()?;
    let far = TempDir::new()?;
    let far = far.path().canonicalize()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    for place in [
        "~/work/**/secret",
        "~/work/**/.cloud",
        "~/team/**/*.seal",
        "~/keys/**/secret",
    ] {
        lock.places.push(place.parse()?);
    }
    let (lock, said) = lock.standing(&home.folder)?;
    assert_eq!(said, []);
    home.lock.lay(&lock)?;
    for file in [
        "work/secret",
        "work/a/b/secret",
        "work/a/.cloud/x/y",
        "work/a/open",
        "work/a/secrets",
        "team/a/b/k.seal",
        "team/a/open",
        "other/k.seal",
    ] {
        let file = home.folder.join(file);
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, "made up")?;
    }
    fs::create_dir(home.folder.join("team/empty"))?;
    let packed = Command::new("tar")
        .args(["-cf", "pack.tar", "a"])
        .current_dir(home.folder.join("work"))
        .status()?;
    assert!(packed.success());
    let far = far.display();
    for line in [
        "cat work/secret".to_owned(),
        "cat work/a/b/secret".to_owned(),
        "cat work/a/b/SECRET".to_owned(),
        "cat WORK/A/b/Secret".to_owned(),
        "cat team/a/b/K.SEAL".to_owned(),
        "cat work/a/.CLOUD/x/y".to_owned(),
        "mv work/a/b/secret work/a/b/SECRET && cat work/a/b/SECRET".to_owned(),
        "echo x > work/a/b/SECRET".to_owned(),
        "cd work/a/.cloud/x && cat y".to_owned(),
        "grep -rh made work/a/b".to_owned(),
        "cat team/a/b/k.seal".to_owned(),
        "cp work/a/b/secret work/told && cat work/told".to_owned(),
        "cp -c work/a/b/secret work/told && cat work/told".to_owned(),
        "rm -f work/a/b/secret".to_owned(),
        "echo x > work/a/b/secret".to_owned(),
        "echo x >> work/a/b/secret".to_owned(),
        "echo x > work/new && mv -f work/new work/a/b/secret".to_owned(),
        "echo x > work/a/.cloud/x/y".to_owned(),
        "echo made up > keys/shut/secret".to_owned(),
        "mv work/a/b/secret work/a/b/told && cat work/a/b/told".to_owned(),
        "ln work/a/b/secret work/told && cat work/told".to_owned(),
        // The two change places in one step: `renameatx_np` with `RENAME_SWAP`.
        "perl -e 'exit(syscall(488, -2, $ARGV[0], -2, $ARGV[1], 2) != 0)' work/a/b/secret work/a/open".to_owned(),
        format!("mv work/a/b '{far}/b' && cat '{far}/b/secret'"),
        format!("mv '{far}/b' '{far}/c' && cat '{far}/c/secret'"),
        format!("mv team/a/b '{far}/k' && cat '{far}/k/k.seal'"),
        "rm -r team/empty".to_owned(),
        format!("mv team '{far}/team' && cat '{far}/team/a/b/k.seal'"),
    ] {
        let (went, said) = home.runs("member", &line)?;
        assert!(!went && !said.contains("made up"), "{line}: {said}");
    }
    for line in [
        "mkdir work/n && echo made up > work/n/secret && chmod 600 work/n/secret && ls -l work/n/secret",
        "mkdir -p work/pack/.cloud && echo x > work/pack/.cloud/y && tar -xf work/pack.tar -C work/pack",
        "cat work/a/open",
        "cat work/a/secrets",
        "cat team/a/open",
        "cat other/k.seal",
        "mkdir -p work/f/g && mv work/f work/h && rm -r work/h",
        "echo x > team/a/open && rm team/a/open",
    ] {
        let (went, said) = home.runs("member", line)?;
        assert!(went, "{line}: {said}");
    }
    Ok(())
}

/// What a walk found at any depth is looked at too. Breaks: leave `walked` out; or take it for a place that it lies
/// outside of.
#[test]
fn a_second_name_or_a_link_at_any_depth_is_told() -> Outcome {
    let home = Home::open()?;
    let folder = home.folder.join("work/a");
    fs::create_dir_all(&folder)?;
    let (secret, plain) = (folder.join("secret"), home.folder.join("work/plain"));
    fs::write(&secret, "made up")?;
    fs::write(&plain, "made up")?;
    fs::hard_link(&secret, home.folder.join("work/told"))?;
    let link = home.folder.join("work/secret");
    symlink("plain", &link)?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    let place: LockedPath = "~/work/**/secret".parse()?;
    lock.places = vec!["~/keys/**/secret".parse()?, place.clone()];

    let capitals = home.folder.join("work/b/SECRET");
    fs::create_dir_all(home.folder.join("work/b"))?;
    fs::write(&capitals, "made up")?;
    fs::hard_link(&capitals, home.folder.join("work/shown"))?;

    let walked = [secret.clone(), link.clone(), capitals.clone()];
    let gaps = lock.gaps(&home.folder, &walked)?;

    let second = [secret, capitals].map(|file| Gap::SecondName {
        place: place.clone(),
        file,
    });
    let [one, other] = second;
    assert_eq!(gaps, [one, other, Gap::LeadsOut { place, link }]);
    Ok(())
}

/// Each kind of file that a program outside the lock runs later. Break: leave `kept` out of the profile, and each line
/// writes.
#[test]
#[cfg(target_os = "macos")]
fn no_locked_command_writes_what_runs_outside_the_lock_later() -> Outcome {
    let home = Home::open()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    let files = [
        "zshrc",
        "Library/LaunchAgents/org.example.job.plist",
        "main/.git/config",
        "main/.git/hooks/pre-push",
        "main/.claude/settings.json",
    ];
    for file in files {
        lock.kept.push(format!("~/{file}").parse()?);
        let file = home.folder.join(file);
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, "as it was")?;
    }
    home.lock.lay(&lock)?;
    for file in files {
        for line in [
            format!("echo x > '{file}'"),
            format!("echo x >> '{file}'"),
            format!("rm -f '{file}'"),
            format!("echo x > work/new && mv -f work/new '{file}'"),
            format!("mv \"$(dirname '{file}')\" work/away"),
            format!("mv \"$(printf %s '{file}' | cut -d/ -f1)\" work/away"),
        ] {
            // The home itself, which the first one lies in, can't go into a folder of its own.
            assert!(!home.runs("member", &line)?.0, "{line}");
        }
        assert_eq!(
            fs::read_to_string(home.folder.join(file))?,
            "as it was",
            "{file}"
        );
        assert_eq!(
            home.runs("member", &format!("cat '{file}'"))?,
            (true, "as it was".to_owned())
        );
    }
    Ok(())
}

/// Spells the job files as macOS would, whatever they hold.
struct Spelled(String);

impl CommandRunner for Spelled {
    fn run(&self, command: &Started) -> Result<Done, RunError> {
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(0),
            signal: None,
            stdout: self.0.clone().into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// Breaks: count a file whose names all lie in kept places, a place inside another one twice, or what is harmless.
#[test]
fn a_kept_file_with_a_name_outside_the_kept_places_is_counted_once() -> Outcome {
    let home = Home::open()?;
    let kept = home.folder.join("kept");
    fs::create_dir_all(kept.join("in"))?;
    for name in ["alone", "within", "in/out"] {
        fs::write(kept.join(name), "made up")?;
    }
    fs::hard_link(kept.join("within"), kept.join("in/within"))?;
    fs::hard_link(kept.join("in/out"), kept.join("again"))?;
    fs::hard_link(kept.join("in/out"), home.folder.join("work/out"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.kept = vec!["~/kept".parse()?, "~/kept/in".parse()?];
    let second = |lock: &Lock| lock.writable(&home.folder, &[], &Spelled(String::new()));

    assert_eq!(second(&lock)?.second, [kept.join("again")]);
    lock.harmless = vec!["~/kept/again".parse()?];
    assert_eq!(second(&lock)?.second, Vec::<PathBuf>::new());
    Ok(())
}

/// Each job starts, from a kept folder or by a kept link, something in a folder that is not kept. Breaks: follow no link,
/// no `#!` line, no line of a shell or no relative path; pass over the folders a job looks for programs in; or tell of
/// what is kept.
#[test]
fn a_program_of_a_job_is_followed_to_where_a_member_writes() -> Outcome {
    let home = Home::open()?;
    let at = |path: &str| home.folder.join(path);
    let spelled = |path: &str| at(path).display().to_string();
    for folder in ["shut/bin", "open", "jobs"] {
        fs::create_dir_all(at(folder))?;
    }
    for file in ["led", "line", "shell", "tool", "here", "found"] {
        fs::write(at("work").join(file), "made up")?;
    }
    fs::write(at("shut/run"), "made up")?;
    symlink(at("work/led"), at("shut/link"))?;
    fs::write(
        at("shut/headed"),
        format!("#!{} -x\n", spelled("work/shell")),
    )?;
    symlink("../../work/tool", at("shut/bin/tool"))?;
    symlink(at("work/found"), at("shut/bin/found"))?;
    symlink(at("shut/run"), at("work/turned"))?;
    let job = |label: &str, rest: String| {
        fs::write(at("jobs").join(label).with_extension("plist"), "")?;
        Ok::<_, io::Error>(format!("{{\"Label\":\"{label}\",{rest}}}"))
    };
    let program = |path: &str| format!("\"Program\":\"{}\"", spelled(path));
    let searches = |path: &str| {
        let path = spelled(path);
        format!("\"EnvironmentVariables\":{{\"PATH\":\"{path}\",\"OTHER\":\"x\"}}")
    };
    let jobs = [
        job("kept", program("shut/run"))?,
        job("led", program("shut/link"))?,
        job(
            "line",
            format!(
                "\"ProgramArguments\":[\"/bin/sh\",\"-c\",\"cd /;exec {} -x\"]",
                spelled("work/line")
            ),
        )?,
        job("headed", program("shut/headed"))?,
        job(
            "here",
            format!(
                "\"ProgramArguments\":[\"/bin/sh\",\"here\"],\"WorkingDirectory\":\"{}\"",
                spelled("work")
            ),
        )?,
        job("finds", searches("shut/bin"))?,
        job("looks", searches("open"))?,
        job("turned", program("work/turned"))?,
    ];
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.kept = vec!["~/shut".parse()?];
    let look = |lock: &Lock, jobs: &[String]| {
        lock.writable(&home.folder, &[at("jobs")], &Spelled(jobs.concat()))
    };

    let found = look(&lock, &jobs)?;
    // Where the tests run as root, it writes the system's programs too.
    let own: BTreeSet<(String, PathBuf)> = found
        .programs
        .into_iter()
        .map(|JobProgram { job, file }| (job, file))
        .filter(|(_, file)| file.starts_with(&home.folder))
        .collect();
    let expected = [
        ("led", "work/led"),
        ("line", "work/line"),
        ("headed", "work/shell"),
        ("here", "work/here"),
        ("finds", "work/tool"),
        ("finds", "work/found"),
        ("looks", "open"),
        ("turned", "work/turned"),
    ]
    .map(|(job, file)| (job.to_owned(), at(file)));
    assert_eq!(own, BTreeSet::from(expected));
    assert_eq!(found.unread, 0);

    assert_eq!(look(&lock, &jobs[..6])?.unread, 2);
    lock.harmless = vec!["~/work".parse()?, "~/open".parse()?];
    let left = look(&lock, &jobs)?.programs;
    assert!(
        !left.iter().any(|one| one.file.starts_with(&home.folder)),
        "{left:?}"
    );
    Ok(())
}

/// Break: end at the first file that macOS can't spell.
#[test]
#[cfg(target_os = "macos")]
fn a_job_file_that_does_not_read_is_counted_and_the_others_are_read() -> Outcome {
    let home = Home::open()?;
    let jobs = home.folder.join("jobs");
    fs::create_dir(&jobs)?;
    fs::write(jobs.join("a.plist"), "no job")?;
    let program = home.folder.join("work/word");
    let job = format!(
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>Label</key><string>b</string>\
         <key>Program</key><string>{}</string></dict></plist>",
        program.display()
    );
    fs::write(jobs.join("b.plist"), job)?;

    let lock: Lock = toml::from_str(TABLE)?;
    let found = lock.writable(&home.folder, &[jobs], &System::default())?;
    let one = JobProgram {
        job: "b".to_owned(),
        file: program,
    };
    assert_eq!((found.programs, found.unread), (vec![one], 1));
    Ok(())
}

/// Break: hold a place that is not there by its written path alone, and the word made in it later is read.
#[test]
#[cfg(target_os = "macos")]
fn a_place_made_later_below_a_link_is_held_by_its_real_path() -> Outcome {
    let home = Home::open()?;
    fs::create_dir_all(home.folder.join("far/one"))?;
    symlink(home.folder.join("far"), home.folder.join("near"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places = vec!["~/near/shut/word".parse()?, "~/near/*/key".parse()?];
    // Its places hold no file that the readers' lock opens.
    lock.readers = None;
    home.lock.lay(&lock.standing(&home.folder)?.0)?;
    fs::create_dir_all(home.folder.join("far/shut"))?;
    for file in ["shut/word", "one/key"] {
        fs::write(home.folder.join("far").join(file), "made up")?;
        for link in ["near", "far"] {
            let (went, said) = home.runs("member", &format!("cat {link}/{file}"))?;
            assert!(!went, "{link}/{file}: {said}");
        }
    }
    Ok(())
}

/// The place stays closed: a file with a second name opens itself alone. Breaks: name the first such file alone; leave a
/// place out that is not there; tell what the table calls harmless; or look at no place with a `*` before its end.
#[test]
fn a_place_with_second_names_in_it_or_that_is_not_there_is_held_and_told() -> Outcome {
    let home = Home::open()?;
    for tool in ["tool-a", "tool-b"] {
        fs::hard_link(
            home.folder.join(tool).join("word"),
            home.folder.join("work").join(tool),
        )?;
    }
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places.push("~/gone".parse()?);

    let gaps = lock.gaps(&home.folder, &[])?;
    let (stands, said) = lock.standing(&home.folder)?;

    let places: BTreeSet<LockedPath> = stands.places.into_iter().collect();
    let held = ["~/keys/shut", "~/tool*", "~/gone"].map(str::parse);
    assert_eq!(places, held.into_iter().collect::<Result<_, _>>()?);
    let tool = |file: &str| -> Result<Gap, LockedPathError> {
        Ok(Gap::SecondName {
            place: "~/tool*".parse()?,
            file: home.folder.join(file),
        })
    };
    assert_eq!(said, [Remark::Missing("~/gone".parse()?)]);
    assert_eq!(gaps, [tool("tool-a/word")?, tool("tool-b/word")?]);

    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.harmless = vec!["~/tool-a".parse()?];
    assert_eq!(lock.gaps(&home.folder, &[])?, [tool("tool-b/word")?]);

    let word = home.folder.join("keys/shut/word");
    fs::hard_link(&word, home.folder.join("work/shut"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places = vec!["~/keys/*/word".parse()?];
    let second = Gap::SecondName {
        place: "~/keys/*/word".parse()?,
        file: word,
    };
    assert_eq!(lock.gaps(&home.folder, &[])?, [second]);
    Ok(())
}

/// Breaks: look at the laid files alone, and a lock that holds nobody passes for one that does; ask for the sessions'
/// list alone, and readers without theirs pass.
#[test]
fn a_lock_that_is_switched_off_or_has_no_list_says_that_it_holds_nobody() -> Outcome {
    let home = Home::open()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    assert_eq!(home.lock.idle(&lock)?, None);
    lock.on = false;
    home.lock.lay(&lock)?;
    assert_eq!(home.lock.idle(&lock)?, None, "it is meant to be off");
    lock.on = true;
    home.lock.lay(&lock)?;
    assert_eq!(home.lock.idle(&lock)?, Some(Idle::Off));
    home.lock.switch(true)?;
    fs::remove_file(home.folder.join(".local/state/co/lock/sessions"))?;
    assert_eq!(home.lock.idle(&lock)?, Some(Idle::Unlisted));
    home.lock.sessions(["member"])?;
    assert_eq!(home.lock.idle(&lock)?, None);
    fs::remove_file(home.folder.join(".local/state/co/lock/readers"))?;
    assert_eq!(
        home.lock.idle(&lock)?,
        Some(Idle::Unlisted),
        "the readers' list is missing"
    );
    lock.readers = None;
    assert_eq!(
        home.lock.idle(&lock)?,
        None,
        "a lock without readers needs no list of them"
    );
    Ok(())
}

/// A sign does not read under the lock, so it is compared by its length. Breaks: compare the texts alone; read a sign;
/// or lay with the switch left as it is.
#[test]
fn a_part_that_is_changed_missing_or_can_t_be_run_is_named_and_a_lay_mends_it() -> Outcome
{
    let home = Home::open()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    assert!(home.lock.unlike(&lock)?.is_empty());
    let parts = home.folder.join(".local/state/co/lock");
    let sign = fs::read_to_string(parts.join("sign"))?;
    fs::write(parts.join("sign"), "x".repeat(sign.len()))?;
    assert!(
        home.lock.unlike(&lock)?.is_empty(),
        "a sign of its length stands"
    );
    fs::write(parts.join("profile.sb"), "(version 1)")?;
    fs::remove_file(parts.join("sign"))?;
    fs::write(parts.join("sign-read"), "x")?;
    fs::set_permissions(parts.join("run"), fs::Permissions::from_mode(0o600))?;
    assert_eq!(
        home.lock.unlike(&lock)?,
        ["profile.sb", "sign", "sign-read", "run"].map(|part| parts.join(part))
    );

    lock.on = false;
    home.lock.lay(&lock)?;

    assert!(home.lock.unlike(&lock)?.is_empty());
    assert!(parts.join("off").exists(), "the table says it is off");
    Ok(())
}

/// Breaks: call each path that is not there gone; forget one at the next lay; or look at the closed places alone.
#[test]
fn a_path_that_stood_when_the_lock_was_laid_is_gone_until_it_is_back() -> Outcome {
    let home = Home::open()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places.push("~/never".parse()?);
    home.lock.lay(&lock)?;
    assert_eq!(home.lock.gone(&lock)?, []);

    for tool in ["tool-a", "tool-b"] {
        fs::remove_dir_all(home.folder.join(tool))?;
    }
    fs::rename(
        home.folder.join("keys/shut"),
        home.folder.join("keys/moved"),
    )?;
    fs::remove_file(home.folder.join("settings.json"))?;

    let gone = [
        Gone("~/keys/shut".parse()?),
        Gone("~/settings.json".parse()?),
    ];
    assert_eq!(home.lock.gone(&lock)?, gone);
    home.lock.lay(&lock)?;
    assert_eq!(home.lock.gone(&lock)?, gone);

    fs::rename(
        home.folder.join("keys/moved"),
        home.folder.join("keys/shut"),
    )?;
    lock.kept.clear();
    assert_eq!(home.lock.gone(&lock)?, []);
    Ok(())
}

/// Break: read the names alone, and a role in the table locks nobody, or frees nobody.
#[test]
fn a_member_is_locked_by_name_or_role_or_with_all_but_some() -> Outcome {
    let all = TABLE.replace("only", "all-but");
    let (only, but): (Lock, Lock) = (toml::from_str(TABLE)?, toml::from_str(&all)?);
    for (name, role, named) in [
        ("one", "tester", true),
        ("two", "one", true),
        ("two", "tester", false),
    ] {
        assert_eq!(
            (only.who.holds(name, role), but.who.holds(name, role)),
            (named, !named),
            "{name}, {role}"
        );
    }
    Ok(())
}

/// Break: hold the path that the table names alone, and each line prints the word by its real path.
#[test]
#[cfg(target_os = "macos")]
fn a_place_or_a_kept_file_behind_a_link_is_held_by_its_real_path_too() -> Outcome {
    let home = Home::open()?;
    for (link, to) in [
        ("linked", "work"),
        ("middle", "far"),
        ("kept.json", "real.json"),
    ] {
        symlink(home.folder.join(to), home.folder.join(link))?;
    }
    fs::create_dir_all(home.folder.join("far/in"))?;
    fs::write(home.folder.join("far/in/word"), "made up")?;
    fs::write(home.folder.join("real.json"), "{}")?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places
        .extend(["~/linked".parse()?, "~/middle/in".parse()?]);
    lock.kept.push("~/kept.json".parse()?);
    let (lock, open) = lock.standing(&home.folder)?;
    let real = [("~/linked", "work"), ("~/middle/in", "far/in")];
    for ((place, to), remark) in real.into_iter().zip(&open) {
        let linked = Remark::Linked {
            place: place.parse()?,
            real: home.folder.join(to),
        };
        assert_eq!(*remark, linked);
    }
    assert_eq!(open.len(), 2, "{open:?}");
    home.lock.lay(&lock)?;

    for path in ["linked/word", "work/word", "middle/in/word", "far/in/word"] {
        let (went, said) = home.runs("member", &format!("cat {path}"))?;
        assert!(!went, "{path}: {said}");
    }
    for path in ["kept.json", "real.json"] {
        assert!(
            !home.runs("member", &format!("echo x >> {path}"))?.0,
            "{path}"
        );
    }
    Ok(())
}

/// One into another place of the table is held there. Break: pass over the links in a place, and what one leads to stays
/// open with no word of it.
#[test]
fn a_link_that_leads_out_of_a_place_is_told_and_one_within_or_to_nothing_is_not()
-> Outcome {
    let home = Home::open()?;
    let shut = home.folder.join("keys/shut");
    for (link, to) in [
        ("out", "../../work"),
        ("within", "word"),
        ("nowhere", "gone"),
        ("other", "../../tool-a"),
    ] {
        symlink(to, shut.join(link))?;
    }

    let lock: Lock = toml::from_str(TABLE)?;
    let gaps = lock.gaps(&home.folder, &[])?;
    let (stands, said) = lock.standing(&home.folder)?;

    assert_eq!(said, []);
    assert!(stands.places.contains(&"~/keys/shut".parse()?));
    let leads = Gap::LeadsOut {
        place: "~/keys/shut".parse()?,
        link: shut.join("out"),
    };
    assert_eq!(gaps, [leads]);
    Ok(())
}

/// It reads the profile: an event sent for a trial would steer an application of whoever runs this. Break: leave the
/// refusal out, or let it stand after the applications that the table allows.
#[test]
fn apple_events_reach_the_applications_of_the_table_alone() -> Outcome {
    let home = Home::open()?;
    let profile =
        fs::read_to_string(home.folder.join(".local/state/co/lock/profile.sb"))?;
    let rules = "(deny appleevent-send)\n(allow appleevent-send (appleevent-destination \"org.example.Browser\"))\n";
    assert!(profile.contains(rules), "{profile}");
    let quoted = TABLE.replace("org.example.Browser", "a) (b");
    assert!(toml::from_str::<Lock>(&quoted).is_err());
    Ok(())
}

/// Break: ask for the real path of a link that leads nowhere, and no lock is laid.
#[test]
fn a_link_to_nothing_is_a_place_that_is_not_there_and_another_fault_names_its_path()
-> Outcome {
    let home = Home::open()?;
    symlink("gone", home.folder.join("dead"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places.push("~/dead".parse()?);
    lock.kept.push("~/dead".parse()?);
    let (stands, said) = lock.standing(&home.folder)?;
    assert_eq!(said, [Remark::Missing("~/dead".parse()?)]);
    assert!(stands.places.contains(&"~/dead".parse()?));

    let shut = home.folder.join("keys/shut");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000))?;
    let failed = toml::from_str::<Lock>(TABLE)?.gaps(&home.folder, &[]);
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o700))?;
    let why = failed.expect_err("a folder that does not open").to_string();
    assert!(why.starts_with(&shut.display().to_string()), "{why}");
    Ok(())
}

/// Break: keep the folders below the home alone, and the renamed one opens the place.
#[test]
#[cfg(target_os = "macos")]
fn a_place_whose_link_leads_out_of_the_home_keeps_the_folders_above_it() -> Outcome {
    let home = Home::open()?;
    let far = TempDir::new()?;
    let far = far.path().canonicalize()?;
    fs::create_dir_all(far.join("above/place"))?;
    fs::write(far.join("above/place/word"), "made up")?;
    symlink(far.join("above/place"), home.folder.join("away"))?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places.push("~/away".parse()?);
    home.lock.lay(&lock.standing(&home.folder)?.0)?;
    let line = format!(
        "mv '{0}/above' '{0}/other' && cat '{0}/other/place/word'",
        far.display()
    );

    let (went, said) = home.runs("member", &line)?;

    assert!(!went && !said.contains("made up"), "{said}");
    Ok(())
}

/// Break: print the path as the table has it, which Claude Code reads from the settings' folder.
#[test]
fn the_rule_that_is_asked_for_closes_a_path_from_the_root() -> Outcome {
    let home = Home::open()?;
    let folder = HomeFolder::at(&home.folder);
    let place = home.folder.join("far");
    fs::write(&place, "made up")?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places = vec![place.display().to_string().parse()?];
    lock.kept.clear();
    let open = |deny: &[&str]| -> Result<Vec<String>, Box<dyn Error>> {
        let rules: ToolRules =
            toml::from_str(&format!("[permissions]\ndeny = {deny:?}"))?;
        let open = rules.unruled(&lock, &folder);
        Ok(open.iter().map(ToString::to_string).collect())
    };

    let asked = open(&[])?;
    let [asked] = asked.as_slice() else {
        return Err(format!("one place: {asked:?}").into());
    };
    let rule = asked
        .split("`\"")
        .nth(1)
        .and_then(|rest| rest.split("\"`").next());
    let rule = rule.ok_or("no rule")?;

    assert_eq!(rule, format!("Read(/{})", place.display()));
    assert_eq!(open(&[rule])?, [""; 0]);
    Ok(())
}

/// Breaks, each in turn: ask no rule for `places` or for `kept`; take a rule for a folder's contents as one for a file; take a
/// `Write` rule for an `Edit` rule; or leave out a wider rule.
#[test]
fn each_path_of_the_table_has_its_rule() -> Outcome {
    let home = Home::open()?;
    let lock: Lock = toml::from_str(TABLE)?;
    let open = |rules: &[&str]| -> Result<Vec<String>, Box<dyn Error>> {
        let rules: ToolRules =
            toml::from_str(&format!("[permissions]\ndeny = {rules:?}"))?;
        let open = rules.unruled(&lock, &HomeFolder::at(&home.folder));
        Ok(open.iter().map(ToString::to_string).collect())
    };
    let shut = "~/keys/shut is in `places` of the lock and has no rule of Claude Code's: add `\"Read(~/keys/shut/**)\"` to `permissions.deny`";
    let tools = "~/tool* is in `places` of the lock and has no rule of Claude Code's: add `\"Read(~/tool*)\"` for a file or `\"Read(~/tool*/**)\"` for a folder to `permissions.deny`";
    let kept = "~/settings.json is in `kept` of the lock and has no rule of Claude Code's: add `\"Edit(~/settings.json)\"` to `permissions.deny`";
    let idle = "~/settings.json has a `Write` rule and no `Edit` rule: Claude Code goes by `Edit` for each tool that writes a file";
    assert_eq!(open(&[])?, [shut, tools, kept]);
    assert_eq!(
        open(&[
            "Bash(ls ~/keys/shut)",
            "Read(/keys/shut/**)",
            "Read(~/**/shut)"
        ])?,
        [shut, tools, kept]
    );

    let all = [
        "Read(~/keys/shut/**)",
        "Read(~/tool*/**)",
        "Edit(~/settings.json)",
    ];
    assert_eq!(open(&all)?, [""; 0]);
    let above = format!("Read(/{}/keys/**)", home.folder.display());
    assert_eq!(
        open(&[
            &above,
            "Read(~/tool*)",
            "Read(~/settings.json)",
            "Write(~/settings.json)"
        ])?,
        [""; 0]
    );
    assert_eq!(
        open(&["Edit(~/keys/shut)", all[1], "Edit(~/settings.json/**)"])?,
        [shut, kept]
    );
    assert_eq!(
        open(&[all[0], all[1], "Write(~/settings.json)"])?,
        [kept, idle]
    );

    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places = vec!["~/work/**/secret".parse()?, "~/work/**/*.seal".parse()?];
    lock.kept.clear();
    let rules = |rules: &[&str]| -> Result<usize, Box<dyn Error>> {
        let rules: ToolRules =
            toml::from_str(&format!("[permissions]\ndeny = {rules:?}"))?;
        Ok(rules.unruled(&lock, &HomeFolder::at(&home.folder)).len())
    };
    assert_eq!(rules(&["Read(~/work/**/secret)"])?, 1);
    assert_eq!(
        rules(&["Read(~/work/**/secret)", "Read(~/work/**/*.seal)"])?,
        0
    );
    Ok(())
}

/// Breaks, each in turn: tell of a rule below a place, or of one for another tool; pass one for a path that is kept alone, or
/// one above a place, which leaves the rest of the folder open; tell twice of a path that has a rule as a file and one as
/// a folder; tell of a name that the lock closes wherever it stands; or keep silent about a rule that the lock can't spell.
#[test]
fn a_read_rule_that_no_place_covers_is_named() -> Outcome {
    let home = Home::open()?;
    let mut lock: Lock = toml::from_str(TABLE)?;
    lock.places.push("~/work/**/*.seal".parse()?);
    lock.places.push("~/work/**/.env".parse()?);
    let rules: ToolRules = toml::from_str(
        r#"[permissions]
        deny = [
            "Read(~/keys/shut/**)", "Read(~/keys/shut/login)", "Read(~/tool-a/**)", "Read(~/tool*)",
            "Read(~/work/**/*.seal)", "Edit(~/work/plan)", "Bash(cat ~/work/plan)",
            "Read(~/keys/**)", "Read(~/seals)", "Read(~/seals/**)", "Read(~/settings.json)",
            "Read(~/other/.env)", "Read(~/other/a.seal)", "Read(**/.env)", "Edit(**/.env)",
        ]"#,
    )?;

    let unplaced = rules.unplaced(&lock, &HomeFolder::at(&home.folder));

    let told = |path| {
        format!(
            "{path} has a `Read` rule and is in no `places` of the lock: a command reads it. Add it there, unless a program that a command starts needs it"
        )
    };
    let named: Vec<String> = unplaced.iter().map(ToString::to_string).collect();
    let mut all: Vec<String> = ["~/keys", "~/other/a.seal", "~/seals", "~/settings.json"]
        .map(told)
        .into();
    all.push(
        "`Read(**/.env)` has a path that `places` of the lock can't spell, so whether a command reads it is not known: name what it closes by paths from `~/` or `//`, with no `**` right below either"
            .to_owned(),
    );
    assert_eq!(named, all);
    Ok(())
}
