//! Every duty of the daemon has a line that says what it may ask for.

use co_cli::cmd::daemon::duties;
use co_fixtures::cost::unlisted;

/// Break: give the daemon a new duty and no line.
#[test]
fn each_duty_has_a_line_of_what_it_may_ask_for() {
    assert_eq!(unlisted(duties::names()), Vec::<String>::new());
}
