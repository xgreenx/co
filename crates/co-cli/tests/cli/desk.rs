//! `co msg` on the binary: the store, session and home a msg command runs with, and the daemon it asks for them.

use co_cli::cmd::msg::Desk;
use co_core::{
    Build,
    Env,
    Home,
    daemon::{
        Reply,
        Request,
        StoreId,
    },
};
use co_fixtures::{
    company_session,
    member_name,
};
use co_messages::envelope::{
    Kind,
    MessageId,
    Outgoing,
    Recipient,
    SentTo,
};
use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{
        BufRead,
        BufReader,
        Write,
    },
    os::unix::net::UnixListener,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
        Stdio,
    },
    sync::atomic::{
        AtomicUsize,
        Ordering,
    },
    thread::{
        self,
        JoinHandle,
    },
};

use crate::ran::short_home;

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A new empty folder under the target's scratch.
fn folder(name: &str) -> PathBuf {
    let n = FOLDERS.fetch_add(1, Ordering::Relaxed);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("desk-{name}-{}-{n}", std::process::id()));
    fs::create_dir_all(&path).expect("the folder is made");
    path
}

/// An environment of `vars` alone.
fn env(vars: &[(&str, &Path)]) -> Env {
    Env(vars
        .iter()
        .map(|(key, value)| (OsString::from(key), value.as_os_str().to_owned()))
        .collect())
}

/// A build folder that is no checkout: a desk that asks git for the main checkout fails on it.
fn no_checkout() -> Build {
    Build::at("/nonexistent/build")
}

/// `co msg <args>` with `input` on standard input, a test store at `tasks`, `local_desk` as the session and `home` as
/// HOME.
fn co_msg(
    args: &[&str],
    tasks: &Path,
    home: &Path,
    input: &str,
) -> Result<Output, Box<dyn Error>> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("msg")
        .args(args)
        .env_clear()
        .env("CO_STORE", tasks)
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_desk")
        .env("HOME", home)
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

#[test]
fn a_test_store_runs_with_the_session_and_home_its_environment_names() {
    let tasks = folder("tasks");
    let home = short_home();
    let desk = Desk::of(
        &env(&[
            ("CO_STORE", &tasks),
            ("CLAUDE_CODE_HOST_SESSION_ID", Path::new("local_beside")),
            ("HOME", home.path()),
        ]),
        &no_checkout(),
    )
    .expect("a desk");
    let socket = Home::at(home.path())
        .daemon_socket(&StoreId::of(&tasks).expect("the store's id"));
    assert_eq!(desk.daemon().expect("its daemon").path(), socket);
    assert_eq!(
        desk,
        Desk {
            tasks,
            copy: true,
            session: company_session("local_beside"),
            home: Home::at(home.path()),
        }
    );
}

#[test]
fn a_test_store_without_a_session_is_refused() {
    let tasks = folder("tasks");
    let refused =
        Desk::of(&env(&[("CO_STORE", &tasks)]), &no_checkout()).expect_err("no session");
    assert_eq!(
        refused.reason(),
        "no session id: run inside a Claude Code session"
    );
}

#[test]
fn a_session_that_is_no_company_session_is_refused() {
    let tasks = folder("tasks");
    let refused = Desk::of(
        &env(&[
            ("CO_STORE", &tasks),
            ("CLAUDE_CODE_HOST_SESSION_ID", Path::new("not one")),
        ]),
        &no_checkout(),
    )
    .expect_err("no company session");
    assert_eq!(refused.reason(), r#"not a company session: "not one""#);
}

/// An empty `CO_STORE` names no copy, and a binary of the sample's settings sends nothing in a company's store.
/// Break: leave the settings out of the desk's question, and a build of a worktree writes the company real messages.
#[test]
fn an_empty_company_tasks_names_no_copy_and_the_sample_reaches_no_company() {
    let refused = Desk::of(
        &env(&[
            ("CO_STORE", Path::new("")),
            ("CLAUDE_CODE_HOST_SESSION_ID", Path::new("local_beside")),
        ]),
        &no_checkout(),
    )
    .expect_err("the company's store, by the sample's binary");
    assert!(
        refused.reason().contains("the sample's settings"),
        "{}",
        refused.reason()
    );
}

#[test]
fn msg_with_no_daemon_is_refused_with_exit_1() -> Result<(), Box<dyn Error>> {
    let out = co_msg(&["inbox"], &folder("tasks"), short_home().path(), "")?;
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr)?,
        "co: co daemon not answering\n"
    );
    assert_eq!(out.stdout, b"");
    Ok(())
}

#[test]
fn a_store_folder_that_is_gone_is_refused_by_name() -> Result<(), Box<dyn Error>> {
    let gone = folder("gone").join("tasks");
    let out = co_msg(&["inbox"], &gone, short_home().path(), "")?;
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8(out.stderr)?;
    assert!(
        said.starts_with(&format!(
            "co: the store {} has no real path: ",
            gone.display()
        )),
        "{said}"
    );
    Ok(())
}

/// The daemon's thread: the request it read, once it answered.
type Served = JoinHandle<Request<Outgoing>>;

/// The daemon of a store, listening at its socket under the home its commands run with, and the folder it made there,
/// removed when it drops.
struct Listening {
    folder: PathBuf,
    socket: PathBuf,
}

impl Listening {
    /// Listens at the socket of the store `tasks` under `home`, and answers one `msg.send` with `sent`: the request it
    /// read.
    fn send(
        tasks: &Path,
        home: &Path,
        sent: SentTo,
    ) -> Result<(Listening, Served), Box<dyn Error>> {
        let socket = Home::at(home).daemon_socket(&StoreId::of(tasks)?);
        let folder = socket.parent().ok_or("a socket in a folder")?.to_owned();
        fs::create_dir_all(&folder)?;
        let listener = UnixListener::bind(&socket)?;
        let listening = Listening { folder, socket };
        let served = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("the command connects");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).expect("the request line reads");
            let request: Request<Outgoing> =
                serde_json::from_str(&line).expect("a msg.send request");
            let mut reply =
                serde_json::to_vec(&Reply::Answer(sent)).expect("a reply serializes");
            reply.push(b'\n');
            reader
                .get_mut()
                .write_all(&reply)
                .expect("the reply is written");
            request
        });
        Ok((listening, served))
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        fs::remove_file(&self.socket).ok();
        fs::remove_dir(&self.folder).ok();
    }
}

/// A copy's `co msg send` asks the daemon under the `HOME` it runs with, where `co daemon --tasks` binds. Break:
/// `Desk::of` asks a copy's daemon under the user database's home; the command finds no daemon there.
#[test]
fn msg_send_on_the_binary_asks_the_store_s_daemon_and_prints_its_answer()
-> Result<(), Box<dyn Error>> {
    let tasks = folder("tasks");
    let sent = SentTo {
        id: "M-0001".parse::<MessageId>()?,
        to: vec![Recipient {
            name: member_name("dev-1"),
            session: company_session("local_dev-1"),
            rang: true,
            due: None,
            deaf: None,
        }],
        unopened: Vec::new(),
        passed_over: Vec::new(),
        draft: None,
        question: None,
        line: None,
    };
    let home = short_home();
    let (listening, served) = Listening::send(&tasks, home.path(), sent)?;
    let out = co_msg(
        &["send", "dev-1", "--body-file", "-"],
        &tasks,
        home.path(),
        "hello\n",
    )?;
    // The command's answer first: one that asked another socket leaves the daemon waiting for a connect.
    assert_eq!(
        String::from_utf8(out.stdout)?,
        "sent M-0001 to dev-1: dev-1; rang the session of dev-1\n\
         it names no request and no row, so its reader has to answer or take it: `--notice` sends one that asks nothing\n"
    );
    assert_eq!(out.status.code(), Some(0));
    let request = served.join().map_err(|_| "the daemon's thread panicked")?;
    drop(listening);
    assert_eq!(
        request,
        Request {
            route: "msg.send".to_owned(),
            ask: Outgoing {
                kind: Kind::Ask,
                address: "dev-1".to_owned(),
                text: "hello\n".to_owned(),
                no_deadline: false,
                merge: None,
                about: None,
            },
        }
    );
    Ok(())
}
