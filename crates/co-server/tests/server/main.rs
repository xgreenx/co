//! co-server's suite: the table, the folder, and the questions and mends in a shell of this computer in place of the
//! machine's.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
};
use co_server::{
    HostKey,
    Login,
    Needs,
    ServerFolder,
    ServerTable,
    Setup,
    SetupError,
};
use tempfile::TempDir;

const LINE: &str = "192.0.2.7 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
const OTHER: &str = "192.0.2.8 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB8eHRwbGhkYFxYVFBMSERAPDg0MCwoJCAcGBQQDAgEA";

/// Runs what a call has the machine run, in a shell here.
struct Here;

impl CommandRunner for Here {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let script = command.argv().last().cloned().unwrap_or_default();
        let shell = ["bash".to_owned(), "-c".to_owned(), script];
        System::default().run(&command.clone().with_argv(shell))
    }
}

/// A machine whose call breaks off after its first answer.
struct Cut;

impl CommandRunner for Cut {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(0),
            signal: None,
            stdout: b"lacks 0\n".to_vec(),
            stderr: Vec::new(),
        })
    }
}

/// A company whose machine needs two files in a folder of this computer.
struct Company {
    home: TempDir,
    folder: ServerFolder,
}

impl Company {
    fn open() -> Company {
        let home = tempfile::tempdir().expect("a folder");
        let folder = ServerFolder::at(home.path().join("machine"));
        Company { home, folder }
    }

    fn server<'a>(&'a self, runner: &'a dyn CommandRunner, login: &str) -> Setup<'a> {
        Setup {
            runner,
            folder: &self.folder,
            setup_key: None,
            login: login.parse().expect("a login"),
        }
    }

    fn needs(&self, brings: &str) -> Needs {
        let at = self.home.path().join("it's here");
        let table = format!(
            "starts = \"starts.sh\"\n[[need]]\nname = \"the file\"\nstands = '''[ -e \"{0}\" ]'''\nbrings = '''{brings} \"{0}\"'''\n",
            at.display()
        );
        let table: ServerTable = toml::from_str(&table).expect("the table");
        let login = "root@192.0.2.7".parse().expect("a login");
        Needs::of(
            &table,
            Some(&login),
            Some("#!/bin/bash\n"),
            "ssh-ed25519 AAAA run\n",
        )
        .expect("its needs")
    }
}

fn key(line: &str) -> HostKey {
    line.parse().expect("a key")
}

/// Breaks: leave the quotes of a question to the shell; or take a mend that did nothing for done.
#[test]
fn what_is_lacking_is_named_until_it_was_brought() {
    let company = Company::open();
    let server = company.server(&Here, "root@192.0.2.7");
    let needs = company.needs("touch");
    let lacking = |needs| {
        let answer = server.answers(needs).expect("an answer");
        let names = answer.lacks.iter().map(|need| need.name.clone());
        names.collect::<Vec<_>>()
    };
    assert!(lacking(&needs).contains(&"the file".to_owned()));
    let file = needs.each().iter().find(|need| need.name == "the file");
    let file = file.expect("the need of the table");

    let idle = company.needs("true");
    let idle = idle.each().iter().find(|need| need.name == "the file");
    let idle = server.bring(idle.expect("the need of the table"));
    assert!(matches!(idle, Err(SetupError::Lacks { .. })), "{idle:?}");

    server.bring(file).expect("the file comes");
    assert!(!lacking(&needs).contains(&"the file".to_owned()));
}

/// Break: take what a call said before it broke off for the whole answer.
#[test]
fn an_answer_that_broke_off_counts_for_nothing() {
    let company = Company::open();
    let needs = company.needs("touch");
    let answer = company.server(&Cut, "root@192.0.2.7").answers(&needs);
    assert!(matches!(answer, Err(SetupError::Cut)), "{answer:?}");
}

/// Break: count a question that the user of the runs can't ask as a yes.
#[test]
fn the_user_of_the_runs_says_what_it_could_not_ask() {
    let company = Company::open();
    let needs = company.needs("touch");
    let mut server = company.server(&Here, "root@192.0.2.7");
    server.login = Login::of_runs(server.login.address);
    let answer = server.answers(&needs).expect("an answer");
    let unasked = answer.unasked.iter().map(|need| need.name.as_str());
    assert_eq!(unasked.collect::<Vec<_>>(), ["the firewall", "the file"]);
}

/// Breaks: write the address of the new machine before all else of it, or take the old one's away.
#[test]
fn a_new_machine_takes_the_old_ones_place_whole() {
    let company = Company::open();
    let (old, new): (Login, Login) = (
        "root@192.0.2.7".parse().expect("a login"),
        "ubuntu@192.0.2.8".parse().expect("a login"),
    );
    let folder = &company.folder;
    folder.trust(&key(LINE)).expect("the old one");
    folder.let_in(&old).expect("who set it up");
    folder.open(&old).expect("its address");

    let next = folder.next();
    next.trust(&key(OTHER)).expect("the new one");
    next.let_in(&new).expect("who sets it up");
    assert_eq!(folder.address().expect("an address"), Some(old.address));
    assert_eq!(folder.host_key().expect("a key"), Some(key(LINE)));

    let at = company.home.path().join("machine/next");
    for name in ["run-key", "run-key.pub"] {
        fs::write(at.join(name), "new").expect("its key");
    }
    next.open(&new).expect("its address");
    folder.replace_by(&next).expect("the new one's turn");
    assert_eq!(folder.address().expect("an address"), Some(new.address));
    assert_eq!(folder.host_key().expect("a key"), Some(key(OTHER)));
    assert_eq!(folder.login().expect("a login"), Some(new));
}

/// A machine that says `self` in place of an answer.
struct Says(&'static str);

impl CommandRunner for Says {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(1),
            signal: None,
            stdout: self.0.into(),
            stderr: self.0.into(),
        })
    }
}

/// Break: print what the machine said as it came.
#[test]
fn what_a_machine_says_steers_no_terminal() {
    let company = Company::open();
    let server = company.server(
        &Says("\u{1b}[2Jall is well\u{1b}]0;title\u{7}\r"),
        "root@192.0.2.7",
    );
    let needs = company.needs("touch");
    let asked = server.answers(&needs).expect_err("no answer");
    let brought = server.bring(&needs.each()[0]).expect_err("nothing came");
    for said in [asked.to_string(), brought.to_string()] {
        assert!(said.contains("all is well"), "{said:?}");
        assert!(!said.contains(['\u{1b}', '\u{7}', '\r']), "{said:?}");
    }
}

/// Breaks: make a new key over the one that is there; or say what the machine lets in without knowing who set it up.
#[test]
fn a_machine_that_was_set_up_by_hand_keeps_its_key() {
    let company = Company::open();
    let mut server = company.server(&Real, "root@192.0.2.7");
    company.folder.trust(&key(LINE)).expect("its key");
    let made = server.run_key().expect("a key");
    let at = company.home.path().join("machine");
    let private = fs::read(at.join("run-key")).expect("the private key");
    fs::remove_file(at.join("run-key.pub")).expect("the public key");
    assert_eq!(server.run_key().expect("the same key"), made);
    assert_eq!(
        fs::read(at.join("run-key")).expect("the private key"),
        private
    );

    let table = toml::from_str("starts = \"s.sh\"\n").expect("the table");
    let needs = Needs::of(&table, None, None, &made).expect("its needs");
    server.runner = &Here;
    server.login = Login::of_runs(server.login.address);
    let answer = server.answers(&needs).expect("an answer");
    let named = |needs: &[&co_server::Need]| {
        needs.iter().any(|need| need.name == "sign-in by key alone")
    };
    assert!(named(&answer.unasked) && !named(&answer.lacks));
}

/// Runs the program of a call as it stands.
struct Real;

impl CommandRunner for Real {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        System::default().run(command)
    }
}

/// Break: take a public key without its private one for a pair.
#[test]
fn a_move_that_was_cut_off_goes_on() {
    let company = Company::open();
    let new: Login = "ubuntu@192.0.2.8".parse().expect("a login");
    for cut in ["known_hosts", "run-key", "run-key.pub", "login"] {
        let next = company.folder.next();
        next.trust(&key(OTHER)).expect("the new one");
        next.let_in(&new).expect("who sets it up");
        let mut server = company.server(&Real, "ubuntu@192.0.2.8");
        server.folder = &next;
        server.run_key().expect("its keys");
        // The address is not there yet, so the move ends before it; what stands from `cut` on never moved.
        let at = company.home.path().join("machine");
        let held = at.join("next").join(cut);
        let aside = company.home.path().join("aside");
        fs::rename(&held, &aside).expect("the file");
        company
            .folder
            .replace_by(&next)
            .expect_err("a file is missing");
        fs::rename(&aside, &held).expect("the file");

        next.trust(&key(OTHER)).expect("once more");
        let shown = server.run_key().expect("its keys");
        next.let_in(&new).expect("who sets it up");
        next.open(&new).expect("its address");
        company
            .folder
            .replace_by(&next)
            .unwrap_or_else(|e| panic!("cut at {cut}: {e}"));
        let moved = company.server(&Real, "ubuntu@192.0.2.8");
        let held = moved.known_run_key().expect("a key");
        assert_eq!(held, Some(shown), "cut at {cut}");
    }
}

/// Break: ask for the public key, and a key that `ssh-keygen` made without it never moves; or keep the old machine's beside
/// the new private one.
#[test]
fn a_key_without_its_public_file_moves() {
    let company = Company::open();
    let new: Login = "ubuntu@192.0.2.8".parse().expect("a login");
    let at = company.home.path().join("machine");
    let next = company.folder.next();
    next.trust(&key(OTHER)).expect("the new one");
    next.let_in(&new).expect("who sets it up");
    next.open(&new).expect("its address");
    fs::write(at.join("run-key.pub"), "old").expect("the old one's");
    fs::write(at.join("next/run-key"), "new").expect("its key");
    company.folder.replace_by(&next).expect("its turn");
    assert_eq!(company.folder.address().expect("one"), Some(new.address));
    assert_eq!(fs::read_to_string(at.join("run-key")).expect("one"), "new");
    assert!(!at.join("run-key.pub").exists());
}

/// Runs what a call has the machine run in a shell here, with the firewall's file and the programs of `bin` in this folder.
struct Under<'a>(&'a Path);

impl CommandRunner for Under<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let at = self.0.display();
        let script = format!(
            "script=$(cat); export PATH={at}/bin:$PATH; eval \"${{script//\\/etc\\/nftables.conf/{at}/nftables.conf}}\""
        );
        let shell = ["bash".to_owned(), "-c".to_owned(), script];
        System::default().run(&command.clone().with_argv(shell))
    }
}

/// Breaks: take the old file away where the new one does not come into force, and the machine starts open the next time; leave
/// one that never came into force; or leave the old one beside one that did.
#[test]
fn a_file_that_does_not_come_into_force_leaves_the_old_one() {
    let company = Company::open();
    let at = company.home.path();
    let program = |name: &str, code: i32| {
        let path = at.join("bin").join(name);
        fs::create_dir_all(at.join("bin")).expect("a folder");
        fs::write(&path, format!("#!/bin/sh\nexit {code}\n")).expect("a program");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("its mode");
    };
    let runner = Under(at);
    let server = company.server(&runner, "root@192.0.2.7");
    let needs = company.needs("touch");
    let mut each = needs.each().iter();
    let firewall = each.find(|need| need.name == "the firewall");
    let firewall = firewall.expect("the firewall");
    let (file, before) = (at.join("nftables.conf"), at.join("nftables.conf.old"));

    program("nft", 0);
    program("systemctl", 1);
    server.bring(firewall).expect_err("nothing restarts");
    assert!(!file.exists());
    fs::write(&file, "closed").expect("the old one");
    server.bring(firewall).expect_err("nothing restarts");
    assert_eq!(fs::read_to_string(&file).expect("the file"), "closed");

    program("systemctl", 0);
    server.bring(firewall).expect("it comes");
    assert_ne!(fs::read_to_string(&file).expect("the file"), "closed");
    assert!(!before.exists());
}

/// Break: load the firewall by a restart, whose stop takes the old rules out before the new ones are read.
#[test]
fn a_firewall_that_does_not_load_leaves_the_old_rules() {
    let company = Company::open();
    let at = company.home.path();
    let (bin, rules) = (at.join("bin"), at.join("rules"));
    fs::create_dir_all(&bin).expect("a folder");
    fs::write(&rules, "closed").expect("the old rules");
    // As the service of Ubuntu: a stop flushes the rules, and a reload that fails changes none.
    let service = format!(
        "#!/bin/sh\ncase $1 in\n  restart) : > '{}'; exit 1 ;;\n  *reload*) exit 1 ;;\nesac\n",
        rules.display()
    );
    for (name, text) in [("nft", "#!/bin/sh\n"), ("systemctl", &service)] {
        let path = bin.join(name);
        fs::write(&path, text).expect("a program");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("its mode");
    }
    let runner = Under(at);
    let server = company.server(&runner, "root@192.0.2.7");
    let needs = company.needs("touch");
    let mut each = needs.each().iter();
    let firewall = each.find(|need| need.name == "the firewall");
    let firewall = firewall.expect("the firewall");

    server.bring(firewall).expect_err("it does not load");
    assert_eq!(fs::read_to_string(&rules).expect("the rules"), "closed");
}

/// The fingerprint is what `ssh-keygen -lf -` prints for the line.
#[test]
fn a_key_has_the_fingerprint_that_ssh_prints() {
    let known = TempDir::new().expect("a folder");
    let file = known.path().join("known");
    fs::write(&file, LINE).expect("the line");
    let words = ["ssh-keygen", "-lf", &file.display().to_string()].map(str::to_owned);
    let command = Command::new(words, std::time::Duration::from_secs(30));
    let printed = System::default().run(&command).expect("ssh-keygen");
    let printed = String::from_utf8_lossy(&printed.stdout).into_owned();
    assert_eq!(
        printed.split_whitespace().nth(1),
        Some(key(LINE).fingerprint().as_str())
    );
}

/// Breaks: take a version that no tool brings, for a repository or for all; or make something from nothing, or from what is not the
/// repository's.
#[test]
fn a_repository_uses_only_what_the_table_brings() {
    let build = TempDir::new().expect("a folder");
    let made = |from: &str| {
        format!("[[repository.\"ada/engine\".made]]\nfrom = [{from}]\nrun = \"true\"\n")
    };
    let outside = "`from` of ada/engine names no file, or one outside the repository";
    for (table, why) in [
        (
            "[repository.\"ada/engine\"]\ntools = { node = \"1.2\" }\n".to_owned(),
            "ada/engine uses node 1.2, which no [[tool]] brings",
        ),
        (
            "[usual]\ntools = { node = \"1.2\" }\n".to_owned(),
            "[usual] uses node 1.2, which no [[tool]] brings",
        ),
        (made(""), outside),
        (made("\"/etc\""), outside),
        (made("\"src/../..\""), outside),
    ] {
        fs::write(build.path().join("server.toml"), &table).expect("the table");
        let read = ServerTable::of(&co_core::Build::at(Path::new(build.path())));
        let refused = read.expect_err("no such table").to_string();
        assert_eq!(refused, format!("server.toml: {why}"), "{table}");
    }
}
