//! The socket a server takes its calls on.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;

use co_cli::cmd::listening::Listening;

/// Breaks, each in turn: bind where others can enter, and anybody on this machine names itself the owner; bind over a
/// live server, and its callers reach another one; leave a stopped server's file, and none starts again.
#[test]
fn a_private_socket_listens_alone_in_a_folder_only_its_user_enters() {
    let home = tempfile::tempdir().expect("a folder");
    let folder = home.path().join("page");
    let listening = Listening {
        command: "co page",
        another: "another server",
        socket: folder.join("page.sock"),
    };
    let listener = listening.bind_private().expect("a new folder is private");
    let mode = fs::metadata(&folder).expect("the folder").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    UnixStream::connect(&listening.socket).expect("it listens");
    let refusal = |listening: &Listening| listening.bind_private().expect_err("it is refused").reason().to_owned();
    assert_eq!(
        refusal(&listening),
        format!("co page: another server answers on {}", listening.socket.display())
    );

    drop(listener);
    drop(listening.bind_private().expect("the stopped one's file is replaced"));

    fs::set_permissions(&folder, Permissions::from_mode(0o750)).expect("the mode");
    assert_eq!(
        refusal(&listening),
        format!("co page: others can enter {}: `chmod 700` it", folder.display())
    );
}
