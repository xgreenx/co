use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::{
        ErrorKind,
        Write,
    },
    os::unix::{
        fs::symlink,
        net::UnixListener,
    },
    path::Path,
    process::Command,
    sync::mpsc::{
        self,
        Receiver,
        RecvTimeoutError,
        TryRecvError,
    },
    time::Duration,
};

use co_watch::{
    kernel::{
        FollowError,
        Kernel,
    },
    watcher::Input,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

/// Long enough for a loaded Mac; the speed target (≤ 100 ms) is measured, not asserted here.
const HEARD_WITHIN: Duration = Duration::from_secs(30);
/// How long a change that must not be heard is waited for; a heard one arrives within a millisecond.
const UNHEARD_FOR: Duration = Duration::from_millis(500);

trait Log {
    fn append(&self, text: &str);
}

impl Log for Path {
    fn append(&self, text: &str) {
        OpenOptions::new()
            .append(true)
            .open(self)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
}

/// What a kernel posts.
trait Heard {
    /// Every input posted up to `last`, each waited for up to `HEARD_WITHIN`. The kernel posts in the order things
    /// happened, so a change made after another one ends the wait for it.
    fn up_to(&self, last: &Input) -> Vec<Input>;
}

impl Heard for Receiver<Input> {
    fn up_to(&self, last: &Input) -> Vec<Input> {
        let mut heard = Vec::new();
        while heard.last() != Some(last) {
            heard.push(self.recv_timeout(HEARD_WITHIN).unwrap());
        }
        heard
    }
}

#[test]
fn an_append_to_a_followed_file_is_heard() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("events.jsonl");
    fs::write(&log, "").unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(&log).unwrap();
    log.append("{}\n");
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Changed(log)
    );
    drop(kernel);
}

/// A path followed again is still one watch. A rename shows it, heard once per watch; kqueue may report one append as
/// two events or merge two into one.
#[test]
fn a_path_followed_twice_is_heard_once() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("events.jsonl");
    let after = folder.path().join("after");
    fs::write(&log, "").unwrap();
    fs::write(&after, "").unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(&log).unwrap();
    kernel.follow(&log).unwrap();
    kernel.follow(&after).unwrap();
    fs::rename(&log, folder.path().join("events.jsonl.old")).unwrap();
    after.append("{}\n");
    let last = Input::Changed(after);
    assert_eq!(inputs.up_to(&last), [Input::Changed(log), last]);
    drop(kernel);
}

#[test]
fn a_new_entry_in_a_followed_folder_is_heard() {
    let folder = tempfile::tempdir().unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(folder.path()).unwrap();
    fs::create_dir(folder.path().join("T-0001")).unwrap();
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Changed(folder.path().to_owned())
    );
    drop(kernel);
}

/// Break: let a write to an entry count as the folder's, and each line of a log in it wakes whoever follows the folder.
#[test]
fn a_write_to_an_entry_of_a_followed_folder_is_not_heard() {
    let folder = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let (log, after) = (folder.path().join("1.log"), elsewhere.path().join("after"));
    fs::write(&log, "").unwrap();
    fs::write(&after, "").unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(folder.path()).unwrap();
    kernel.follow(&after).unwrap();
    log.append("a line\n");
    after.append("{}\n");
    let last = Input::Changed(after);
    assert_eq!(inputs.up_to(&last), [last]);
    drop(kernel);
}

/// A file renamed away is heard once and no longer followed: its writes under the new name are not the path's, and
/// a new file at the path is followed afresh.
#[test]
fn a_followed_file_renamed_away_is_heard_once_and_dropped() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("events.jsonl");
    let moved = folder.path().join("events.jsonl.old");
    fs::write(&log, "").unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(&log).unwrap();
    fs::rename(&log, &moved).unwrap();
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Changed(log.clone())
    );
    moved.append("{}\n");
    assert_eq!(
        inputs.recv_timeout(UNHEARD_FOR),
        Err(RecvTimeoutError::Timeout)
    );
    fs::write(&log, "").unwrap();
    kernel.follow(&log).unwrap();
    log.append("{}\n");
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Changed(log)
    );
    drop(kernel);
}

#[test]
fn a_followed_file_that_does_not_exist_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("missing");
    let (sender, _inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    let followed = kernel.follow(&missing);
    assert!(
        matches!(&followed, Err(FollowError::Open { path, source }) if *path == missing && source.kind() == ErrorKind::NotFound),
        "{followed:?}"
    );
    drop(kernel);
}

/// A link planted in a followed folder is never followed: it could point at a key file.
#[test]
fn a_link_is_not_followed() {
    let folder = tempfile::tempdir().unwrap();
    let key = folder.path().join("key.pem");
    fs::write(&key, "").unwrap();
    let transcript = folder.path().join("session.jsonl");
    symlink(&key, &transcript).unwrap();
    let (sender, _inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    let followed = kernel.follow(&transcript);
    assert!(
        matches!(&followed, Err(FollowError::Kind { path }) if *path == transcript),
        "{followed:?}"
    );
    drop(kernel);
}

/// Only a regular file or a folder is followed; a socket or a pipe is refused, never opened to wait on.
#[test]
fn a_socket_is_not_followed() {
    let folder = tempfile::tempdir().unwrap();
    let transcript = folder.path().join("session.jsonl");
    let socket = UnixListener::bind(&transcript).unwrap();
    let (sender, _inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    let followed = kernel.follow(&transcript);
    assert!(
        matches!(&followed, Err(FollowError::Kind { path }) if *path == transcript),
        "{followed:?}"
    );
    drop(kernel);
    drop(socket);
}

/// A pipe opens without a writer only because the open never blocks; it is then refused as no plain file.
#[test]
fn a_pipe_is_not_followed() {
    let folder = tempfile::tempdir().unwrap();
    let transcript = folder.path().join("session.jsonl");
    assert!(
        Command::new("mkfifo")
            .arg(&transcript)
            .status()
            .unwrap()
            .success()
    );
    let (sender, _inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    let followed = kernel.follow(&transcript);
    assert!(
        matches!(&followed, Err(FollowError::Kind { path }) if *path == transcript),
        "{followed:?}"
    );
    drop(kernel);
}

/// A file replaced by a rename over it, as git and every atomic writer replace one, is heard and followed again at
/// its path: the new file's writes are heard with no second `follow`. A writer still holding the old file open does
/// not delay it; inotify then says so only through the link count (IN_ATTRIB).
#[test]
fn a_followed_file_replaced_by_a_rename_is_followed_again() {
    let folder = tempfile::tempdir().unwrap();
    let plan = folder.path().join("plan.md");
    fs::write(&plan, "# T-0001\n").unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(&plan).unwrap();
    let [replaced, written] =
        ["replaced", "written"].map(|name| folder.path().join(name));
    for after in [&replaced, &written] {
        fs::write(after, "").unwrap();
        kernel.follow(after).unwrap();
    }
    let held = OpenOptions::new().append(true).open(&plan).unwrap();
    let new = folder.path().join("plan.md.new");
    fs::write(&new, "# T-0001\n| row |\n").unwrap();
    fs::rename(&new, &plan).unwrap();
    replaced.append("x");
    let heard = inputs.up_to(&Input::Changed(replaced));
    assert_eq!(
        heard.first(),
        Some(&Input::Changed(plan.clone())),
        "{heard:?}"
    );
    (&held).write_all(b"| a row the old file took |\n").unwrap();
    written.append("x");
    let heard = inputs.up_to(&Input::Changed(written));
    assert!(
        !heard.contains(&Input::Changed(plan.clone())),
        "the old file's writes are not the path's: {heard:?}"
    );
    plan.append("| another row |\n");
    inputs.up_to(&Input::Changed(plan));
    drop(held);
    drop(kernel);
}

/// A file replaced by a link is heard, then dropped: the link is not followed, and the loop hears why.
#[test]
fn a_followed_file_replaced_by_a_link_is_dropped() {
    let folder = tempfile::tempdir().unwrap();
    let transcript = folder.path().join("session.jsonl");
    fs::write(&transcript, "").unwrap();
    let key = folder.path().join("key.pem");
    fs::write(&key, "").unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(&transcript).unwrap();
    let link = folder.path().join("link");
    symlink(&key, &link).unwrap();
    fs::rename(&link, &transcript).unwrap();
    let heard = inputs.up_to(&Input::Dropped(transcript.clone()));
    assert_eq!(
        heard.first(),
        Some(&Input::Changed(transcript)),
        "{heard:?}"
    );
    key.append(concat!("-----BEGIN ", "PRIVATE KEY-----\n"));
    assert_eq!(
        inputs.recv_timeout(UNHEARD_FOR),
        Err(RecvTimeoutError::Timeout)
    );
    drop(kernel);
}

/// An exit is heard once: the process is no longer awaited after it.
#[test]
fn a_followed_process_s_exit_is_heard_once() {
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.await_exit(child.id()).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Exited(child.id())
    );
    assert_eq!(
        inputs.recv_timeout(UNHEARD_FOR),
        Err(RecvTimeoutError::Timeout)
    );
    drop(kernel);
}

/// A process awaited while another's exit may still be unread is not taken for exited, and both exits are heard:
/// kqueue keeps an unread exit's watch, so the listener's re-sent watches fail for no process.
#[test]
fn an_await_beside_an_unread_exit_hears_each_exit_once() {
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    for _ in 0..10 {
        let mut gone = Command::new("sleep").arg("30").spawn().unwrap();
        let mut live = Command::new("sleep").arg("30").spawn().unwrap();
        kernel.await_exit(gone.id()).unwrap();
        gone.kill().unwrap();
        kernel.await_exit(live.id()).unwrap();
        assert_eq!(
            inputs.recv_timeout(HEARD_WITHIN).unwrap(),
            Input::Exited(gone.id())
        );
        assert_eq!(
            inputs.try_recv(),
            Err(TryRecvError::Empty),
            "a live process was taken for exited"
        );
        live.kill().unwrap();
        assert_eq!(
            inputs.recv_timeout(HEARD_WITHIN).unwrap(),
            Input::Exited(live.id())
        );
        gone.wait().unwrap();
        live.wait().unwrap();
    }
    assert_eq!(
        inputs.recv_timeout(UNHEARD_FOR),
        Err(RecvTimeoutError::Timeout)
    );
    drop(kernel);
}

/// A kernel dropped by its owner stops as asked: it posts no stop notice, and its listener lets go of the channel.
#[test]
fn a_kernel_stopped_as_asked_posts_nothing() {
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    drop(kernel);
    assert_eq!(inputs.try_recv(), Err(TryRecvError::Disconnected));
}

#[test]
fn a_process_already_gone_is_heard_as_exited_at_once() {
    let mut child = Command::new("true").spawn().unwrap();
    child.wait().unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.await_exit(child.id()).unwrap();
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Exited(child.id())
    );
    let log = tempfile::NamedTempFile::new().unwrap();
    kernel.follow(log.path()).unwrap();
    log.as_file().write_all(b"{}\n").unwrap();
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Changed(log.path().to_owned())
    );
    drop(kernel);
}

/// A file removed while a process still holds it open is heard at once, as macOS's kqueue tells it; inotify says so
/// only through the link count's change (IN_ATTRIB) until the last holder closes it.
#[test]
fn a_followed_file_removed_while_held_open_is_heard() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("events.jsonl");
    fs::write(&log, "").unwrap();
    let held = OpenOptions::new().append(true).open(&log).unwrap();
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    kernel.follow(&log).unwrap();
    fs::remove_file(&log).unwrap();
    assert_eq!(
        inputs.recv_timeout(HEARD_WITHIN).unwrap(),
        Input::Changed(log)
    );
    drop(held);
    drop(kernel);
}

/// Breaks: hear of the time before the wall clock says it; keep the time that another replaced; or leave out one that has
/// passed.
#[test]
fn the_time_asked_for_last_is_heard_once_it_has_come() {
    let (sender, inputs) = mpsc::channel();
    let kernel = Kernel::start(sender).unwrap();
    let past = Timestamp::now() - SignedDuration::from_hours(1);
    kernel.wake_at(Some(past)).unwrap();
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Due);
    kernel
        .wake_at(Some(Timestamp::now() + SignedDuration::from_hours(1)))
        .unwrap();
    let soon = Timestamp::now() + SignedDuration::from_secs(1);
    kernel.wake_at(Some(soon)).unwrap();
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Due);
    assert!(Timestamp::now() >= soon);
    kernel.wake_at(None).unwrap();
    assert_eq!(
        inputs.recv_timeout(UNHEARD_FOR),
        Err(RecvTimeoutError::Timeout)
    );
    drop(kernel);
}
