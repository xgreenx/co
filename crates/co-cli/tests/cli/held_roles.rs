//! The fact roles a session holds, as co's company reads its member's roles in the directory: `co memory propose`
//! compares a note with the facts kept for them, and a session of no member holds none.

use std::collections::BTreeMap;
use std::ffi::OsString;

use co_cli::Company;
use co_core::{Build, Env, SystemClock};
use co_fixtures::tasks::TaskFolder;
use co_memory::HeldRoles;

/// Each member holds the fact roles of its own company roles, and a session of no member none. Break: a member's
/// roles not read, or a member given every role the directory names.
#[test]
fn a_member_holds_the_fact_roles_of_its_company_roles() {
    let folder = TaskFolder::open();
    folder.staffed();
    let home = tempfile::tempdir().expect("a home");
    let held = |key: &str| {
        let env = Env(BTreeMap::from([
            (OsString::from("COMPANY_TASKS"), folder.root().as_os_str().to_owned()),
            (OsString::from("HOME"), home.path().as_os_str().to_owned()),
            (
                OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
                OsString::from(format!("local_{key}")),
            ),
        ]));
        let company = Company::new(&env, Build::compiled(), SystemClock);
        let store = company.reader().expect("the store");
        company.held_roles(store).expect("the roles")
    };

    assert_eq!(held("manager"), HeldRoles::of(["manager"]));
    assert_eq!(held("team-lead"), HeldRoles::of(["team-lead"]));
    assert_eq!(held("developer"), HeldRoles::of(["developer"]));
    assert_eq!(held("stranger"), HeldRoles::default());
}
