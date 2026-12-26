//! The socket a server takes its calls on.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::{
        fs::PermissionsExt as _,
        net::UnixStream,
    },
};

use co_cli::cmd::listening::Listening;
use co_core::daemon::SOCKET_PATH_MAX;
use co_fixtures::daemon::Played;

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
    let mode = fs::metadata(&folder)
        .expect("the folder")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    UnixStream::connect(&listening.socket).expect("it listens");
    let refusal = |listening: &Listening| {
        listening
            .bind_private()
            .expect_err("it is refused")
            .reason()
            .to_owned()
    };
    assert_eq!(
        refusal(&listening),
        format!(
            "co page: another server answers on {}",
            listening.socket.display()
        )
    );

    drop(listener);
    fs::remove_file(&listening.socket).expect("its file");
    Played::ended(&listening.socket);
    drop(
        listening
            .bind_private()
            .expect("the stopped one's file is replaced"),
    );

    fs::set_permissions(&folder, Permissions::from_mode(0o750)).expect("the mode");
    assert_eq!(
        refusal(&listening),
        format!(
            "co page: others can enter {}: `chmod 700` it",
            folder.display()
        )
    );
}

/// Break: stage the socket under its own name and more, and a server whose socket has the longest path never starts.
#[test]
fn a_socket_with_the_longest_path_listens() {
    let home = tempfile::tempdir().expect("a folder");
    let around = home.path().join("x").join("page.sock").as_os_str().len() - 1;
    let fill = SOCKET_PATH_MAX
        .checked_sub(around)
        .expect("a short temporary folder");
    let listening = Listening {
        command: "co page",
        another: "another server",
        socket: home.path().join("x".repeat(fill)).join("page.sock"),
    };
    assert_eq!(listening.socket.as_os_str().len(), SOCKET_PATH_MAX);
    let listener = listening.bind().expect("it fits an address");
    UnixStream::connect(&listening.socket).expect("it listens");
    drop(listener);
}
