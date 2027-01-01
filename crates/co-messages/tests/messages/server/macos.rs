//! What only macOS does.

use co_core::daemon::Caller;
use co_messages::server::Peer as _;
use nix::sys::socket::audit_token_t;

#[test]
fn a_pid_version_past_two_to_the_31_names_its_process_as_libbsm_does() {
    let mut token = audit_token_t::default();
    token.val[5] = 4242;
    token.val[7] = 0x8000_0001;
    assert_eq!(
        Caller::of_token(&token),
        Caller {
            pid: 4242,
            pid_version: i32::MIN + 1,
        }
    );
}
