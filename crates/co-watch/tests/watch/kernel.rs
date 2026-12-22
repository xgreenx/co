use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;

use co_watch::kernel::{FollowError, Kernel};
use co_watch::watcher::Input;

/// Long enough for a loaded Mac; the speed target (≤ 100 ms) is measured, not asserted here.
const HEARD_WITHIN: Duration = Duration::from_secs(5);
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
    /// Every input posted until none follows within `UNHEARD_FOR`, waiting up to `HEARD_WITHIN` for the first.
    fn all_heard(&self) -> Vec<Input>;
}

impl Heard for Receiver<Input> {
    fn all_heard(&self) -> Vec<Input> {
        let mut heard: Vec<Input> = self.recv_timeout(HEARD_WITHIN).into_iter().collect();
        heard.extend(std::iter::from_fn(|| self.recv_timeout(UNHEARD_FOR).ok()));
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
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Changed(log));
    drop(kernel);
}

/// A path followed again is still one watch: an append is heard as often as under one follow. (kqueue reports an
/// append as a write and an extend, so one follow hears it twice there.)
#[test]
fn a_path_followed_twice_is_heard_as_often_as_once() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("events.jsonl");
    fs::write(&log, "").unwrap();
    let (once_sender, once) = mpsc::channel();
    let (twice_sender, twice) = mpsc::channel();
    let following_once = Kernel::start(once_sender).unwrap();
    let following_twice = Kernel::start(twice_sender).unwrap();
    following_once.follow(&log).unwrap();
    following_twice.follow(&log).unwrap();
    following_twice.follow(&log).unwrap();
    log.append("{}\n");
    let heard_once = once.all_heard();
    assert_eq!(heard_once.first(), Some(&Input::Changed(log)));
    assert_eq!(twice.all_heard(), heard_once);
    drop(following_once);
    drop(following_twice);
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
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Changed(log.clone()));
    moved.append("{}\n");
    assert_eq!(inputs.recv_timeout(UNHEARD_FOR), Err(RecvTimeoutError::Timeout));
    fs::write(&log, "").unwrap();
    kernel.follow(&log).unwrap();
    log.append("{}\n");
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Changed(log));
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
    assert!(Command::new("mkfifo").arg(&transcript).status().unwrap().success());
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
    let held = OpenOptions::new().append(true).open(&plan).unwrap();
    let new = folder.path().join("plan.md.new");
    fs::write(&new, "# T-0001\n| row |\n").unwrap();
    fs::rename(&new, &plan).unwrap();
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Changed(plan.clone()));
    while inputs.recv_timeout(UNHEARD_FOR).is_ok() {}
    (&held).write_all(b"| a row the old file took |\n").unwrap();
    assert_eq!(
        inputs.recv_timeout(UNHEARD_FOR),
        Err(RecvTimeoutError::Timeout),
        "the old file's writes are not the path's"
    );
    plan.append("| another row |\n");
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Changed(plan.clone()));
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
    let mut heard = Vec::new();
    while let Ok(input) = inputs.recv_timeout(UNHEARD_FOR.max(HEARD_WITHIN / 5)) {
        heard.push(input);
    }
    assert_eq!(heard.first(), Some(&Input::Changed(transcript.clone())), "{heard:?}");
    assert_eq!(heard.last(), Some(&Input::Dropped(transcript.clone())), "{heard:?}");
    key.append(concat!("-----BEGIN ", "PRIVATE KEY-----\n"));
    assert_eq!(inputs.recv_timeout(UNHEARD_FOR), Err(RecvTimeoutError::Timeout));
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
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Exited(child.id()));
    assert_eq!(inputs.recv_timeout(UNHEARD_FOR), Err(RecvTimeoutError::Timeout));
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
        assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Exited(gone.id()));
        assert_eq!(
            inputs.try_recv(),
            Err(TryRecvError::Empty),
            "a live process was taken for exited"
        );
        live.kill().unwrap();
        assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Exited(live.id()));
        gone.wait().unwrap();
        live.wait().unwrap();
    }
    assert_eq!(inputs.recv_timeout(UNHEARD_FOR), Err(RecvTimeoutError::Timeout));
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
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Exited(child.id()));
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
    assert_eq!(inputs.recv_timeout(HEARD_WITHIN).unwrap(), Input::Changed(log));
    drop(held);
    drop(kernel);
}
