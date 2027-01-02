//! Steps that count as one: with `or` between them, and by the name of a group.

use super::{
    SMALL,
    Says::{
        self,
        Holds,
        Not,
        Open,
    },
    says_of,
    told,
};
use co_intents::{
    Answer,
    Check,
    CrateFacts,
    Groups,
    Outcome,
    Program,
};
use std::fs;
use tempfile::TempDir;

/// What the check of these lines finds in `small.rs` with the groups of `list`, or why it does not run.
pub(super) fn run(list: &str, lines: &str) -> Result<Answer, String> {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join("small.flow"), &*SMALL).expect("the facts");
    let facts = CrateFacts::read(folder.path()).expect("facts");
    let groups = Groups::read(list).expect("groups");
    let text = format!("check it\n{lines}");
    let checks = Check::read_with(&text, &groups).map_err(|why| why.to_string())?;
    let answer = checks[0].run(&Program::new(&facts));
    answer.map_err(|why| why.to_string())
}

pub(super) fn says(list: &str, lines: &str) -> Vec<(String, Says)> {
    says_of(run(list, lines).expect("an answer"))
}

const GATE: &str = "group gate\ncall of asked\ncall of owner";

/// The same of a name, and of its steps with `or` between them.
fn of_both(lines: impl Fn(&str) -> String) -> Vec<(String, Says)> {
    let by_name = says(GATE, &lines("gate"));
    assert_eq!(by_name, says("", &lines("call of asked or call of owner")));
    by_name
}

#[test]
fn a_group_stands_before_a_place() {
    let after = |function: &str| {
        of_both(|gate| {
            format!("find call of Db::act\nwhere in {function}\nmust after {gate}")
        })
    };
    assert_eq!(after("either"), told([("either", Holds)]));
    assert_eq!(after("neither"), told([("neither", Not)]));
    let not_after = |function: &str| {
        of_both(|gate| {
            format!("find call of Db::act\nwhere in {function}\nmust not after {gate}")
        })
    };
    assert_eq!(not_after("either"), told([("either", Not)]));
    assert_eq!(not_after("by_const"), told([("by_const", Holds)]));
}

#[test]
fn a_group_stands_behind_a_place() {
    let then = |function: &str| {
        says(
            "group ending\ncall of Db::act\ncall of Db::tip",
            &format!("find call of Db::commit\nwhere in {function}\nmust then ending"),
        )
    };
    assert_eq!(then("landed"), told([("landed", Not)]));
    assert_eq!(
        says(
            "group ending\ncall of Db::act\ncall of Db::tip",
            "find call of asked\nwhere in either\nmust then ending"
        ),
        told([("either", Holds)])
    );
}

#[test]
fn a_group_is_what_is_looked_for() {
    assert_eq!(
        of_both(|gate| format!("find {gate}\nwhere in either\nmust in either")),
        told([("either", Holds), ("either", Holds)])
    );
    assert_eq!(
        of_both(|gate| format!("find {gate}\nwhere in neither\nmust in either")),
        told([("neither", Not)])
    );
}

#[test]
fn a_value_comes_from_a_group() {
    let list = "group place\ncall of Home::path\nread of Row.owner";
    let from = |function: &str| {
        says(
            list,
            &format!(
                "find call of Store::write\nwhere in {function}\nmust arg path from place"
            ),
        )
    };
    assert_eq!(from("good"), told([("good", Holds)]));
    assert_eq!(from("field"), told([("field", Holds)]));
    assert_eq!(from("wrong"), told([("wrong", Not)]));
}

/// Each function of it gives the case.
#[test]
fn a_case_is_one_of_each_step() {
    let gave = |case: &str| {
        says(
            "group pass\ncall of checked\ncall of Db::commit",
            &format!(
                "find call of Store::write\nwhere in good\nmust after pass gave {case}"
            ),
        )
    };
    assert_eq!(gave("Ok"), told([("good", Holds)]));
    assert_eq!(gave("Err"), told([("good", Not)]));
}

#[test]
fn a_way_comes_through_a_group() {
    let list = "group door\ncall of outer\ncall of outer2";
    let inside = |function: &str| {
        says(
            list,
            &format!("find call of Store::write\nwhere in {function}\nmust in door"),
        )
    };
    assert_eq!(inside("inner"), told([("inner", Holds)]));
    assert_eq!(inside("good"), told([("good", Not)]));
    assert_eq!(
        run(
            "group stored\ncall of outer\nset of Bag.name",
            "find call of inner\nmust in stored"
        ),
        Err(
            "line 3, column 9: a way comes through functions alone, and the group `stored` has other steps too"
                .to_owned()
        )
    );
}

/// What a name that is gone stood for may run under another one, so its absence proves nothing; what the others do still does.
#[test]
fn a_name_that_is_gone_is_told_and_makes_no_answer() {
    let list = "# of the small crate\ngroup gate # one\n\ncall of asked\ncall of ownre";
    let asked = |lines: &str| run(list, lines).expect("an answer");
    let after = |function: &str, how: &str| {
        says_of(asked(&format!(
            "find call of Db::act\nwhere in {function}\nmust {how}after gate"
        )))
    };
    assert_eq!(after("either", ""), told([("either", Open)]));
    assert_eq!(after("either", "not "), told([("either", Not)]));
    assert_eq!(after("by_const", "not "), told([("by_const", Open)]));
    let list = "group place\ncall of Home::path\ncall of Home::gone";
    let from = |function: &str| {
        says(
            list,
            &format!(
                "find call of Store::write\nwhere in {function}\nmust arg path from place"
            ),
        )
    };
    assert_eq!(from("good"), told([("good", Holds)]));
    assert_eq!(from("wrong"), told([("wrong", Open)]));

    // Each place that is found holds, and others may be missing.
    let answer = asked("find gate\nwhere in either\nmust in either");
    assert_eq!(answer.outcome(), Outcome::Open);
    let text = answer.to_string();
    assert!(
        text.contains(
            "  gone from the group `gate`, line 5 of the list: no function is called `ownre`; near are small::owner\n"
        ),
        "{text}"
    );
    assert!(text.contains("\n  gate: small::asked\n"), "{text}");
}

#[test]
fn a_group_of_which_nothing_is_left_is_refused() {
    assert_eq!(
        run("group gate\ncall of aksed", "find call of Db::act\nmust after gate"),
        Err(
            "line 3, column 12: the code has nothing that the group `gate` names: no function is called `aksed`; near are small::asked"
                .to_owned()
        )
    );
}

/// A name written in the check itself is the check's own fault.
#[test]
fn a_missing_name_beside_a_group_is_refused() {
    assert_eq!(
        run(
            GATE,
            "find call of Db::act\nmust after gate or call of ownre"
        ),
        Err(
            "line 3, column 28: no function is called `ownre`; near are small::owner"
                .to_owned()
        )
    );
}

#[test]
fn a_name_has_several_words_and_the_longest_counts() {
    let list = "group slow\ncall of asked\ngroup slow call\ncall of owner";
    assert!(Groups::read(list).is_ok());
    let paths = |lines: &str| {
        let answer = run(list, lines).expect("an answer");
        answer
            .meant
            .into_iter()
            .map(|one| (one.said, one.paths))
            .collect::<Vec<_>>()
    };
    let meant = |said: &str, path: &str| (said.to_owned(), vec![path.to_owned()]);
    assert_eq!(
        paths("find slow  call\nmust not after slow"),
        [
            meant("slow call", "small::owner"),
            meant("slow", "small::asked")
        ]
    );
}

#[test]
fn a_group_holds_one_above_it() {
    let list = "group gate\ncall of asked\ngroup any gate\ngate or call of owner";
    let check = "find call of Db::act\nwhere in either\nmust after any gate";
    assert_eq!(says(list, check), told([("either", Holds)]));
}

#[test]
fn a_wrong_list_is_named_with_its_place() {
    let wrong = |list: &str| {
        Groups::read(list)
            .map(|_| ())
            .map_err(|why| why.to_string())
    };
    assert_eq!(
        wrong("call of asked"),
        Err("line 1, column 1: a step of a list stands behind a line `group` and its name".to_owned())
    );
    assert_eq!(
        wrong("group gate\ngroup door\ncall of asked"),
        Err(
            "line 1, column 1: the group has no step: what does its name stand for?"
                .to_owned()
        )
    );
    assert_eq!(
        wrong("group gate\ncall of asked\ngroup gate\ncall of owner"),
        Err("line 3, column 1: the list has a group `gate` already".to_owned())
    );
    assert_eq!(
        ["group gate or door", "group call gate", "group gate::door"]
            .map(|list| Groups::read(list).map(|_| ()).map_err(|why| why.column)),
        [Err(12), Err(7), Err(7)]
    );
    assert_eq!(
        wrong("group gate\nasked"),
        Err(
            "line 2, column 1: `call of`, `make of`, `set of`, `read of` or a group is expected, not `asked`"
                .to_owned()
        )
    );
}

/// The name of a group is offered where one is nearly written.
#[test]
fn a_misspelt_group_is_told() {
    let why = run(GATE, "find gaet\nmust in either").expect_err("no group");
    assert!(why.ends_with("not `gaet`; did you mean `gate`?"), "{why}");
}
