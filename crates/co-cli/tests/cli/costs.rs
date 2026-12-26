//! Every duty of the daemon has a line that says what it may ask for, or a reason why it has none.

use co_cli::cmd::daemon::duties;
use co_fixtures::cost::unlisted;

/// Breaks: give the daemon a new duty with neither a line nor a reason; or let such a duty pass.
#[test]
fn each_duty_has_a_line_of_what_it_may_ask_for_or_a_reason() {
    assert_eq!(unlisted(duties::names()), Vec::<String>::new());
    let faults = unlisted(duties::names().into_iter().chain(["a-new-one"]));
    assert!(
        matches!(&faults[..], [fault] if fault.contains("`a-new-one`")),
        "{faults:?}"
    );
}
