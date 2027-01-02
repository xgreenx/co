//! What a summary says was tried and failed, in the forms that members write it.

use co_store::task::Summary;

fn tried(text: &str) -> Vec<String> {
    let summary = Summary {
        at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
        by: "local_builder".to_owned(),
        text: text.to_owned(),
    };
    summary.tried()
}

/// Breaks: read the part behind it as more of it; take two entries for one; lose the second line of an entry; or read a bullet
/// with a colon as another part.
#[test]
fn each_entry_of_the_part_comes_by_itself() {
    let listed = "**Done:** the oven.\n\n**Tried and failed**\n- A second oven: the fuse\n  blew.\n- Gas: no pipe.\n\
                  **Promised:** a cake.\n- Bread.\n";
    assert_eq!(
        tried(listed),
        ["A second oven: the fuse blew.", "Gas: no pipe."]
    );
    for one in [
        "- **Tried and failed:** gas, no pipe.\n- **Limits:** none.\n",
        "**Tried and failed:** gas, no pipe. **Promised:** a cake.\n",
        "## Tried and failed\n\ngas, no pipe.\n\n## Next\n\nbread\n",
        "Done: the oven\nTried and failed: gas, no pipe.\nKnown from the work: heat\n",
        "**Tried:** gas, no pipe.\n",
        "**Left:** nothing. **Tried and failed:** gas, no pipe.\n",
        "**Tried and dropped:** gas, no pipe.\n",
        "**Tried, and what came of it**\n- gas, no pipe.\n",
        "## Tried and wrong\n- gas, no pipe.\n",
        "**Failed:** gas, no pipe.\n",
        "**Failed on the way**\n- gas, no pipe.\n",
    ] {
        assert_eq!(tried(one), ["gas, no pipe."], "{one}");
    }
}

/// Breaks: take an entry with a name in bold for another part, and lose it with all behind it; or another part of the same list for
/// an entry.
#[test]
fn an_entry_may_begin_with_a_name_in_bold() {
    for (text, entries) in [
        (
            "**Tried and failed**\n- **Gas**: no pipe.\n- Coal: it smokes.\n",
            vec!["**Gas**: no pipe.", "Coal: it smokes."],
        ),
        (
            "- **Tried and failed:**\n  - **Gas**: no pipe.\n- **Promised:** a cake.\n",
            vec!["**Gas**: no pipe."],
        ),
    ] {
        assert_eq!(tried(text), entries, "{text}");
    }
}

/// Breaks: make a draft of the word that there was nothing, or of a summary without the part; or lose an entry that only begins with
/// that word.
#[test]
fn nothing_tried_is_no_entry() {
    for none in [
        "**Tried and failed:** nothing.\n- **Promised:** a cake.\n",
        "- **Tried and failed:** none so far.\n",
        "**Tried and failed:** nothing. The second oven is the baker's, and it runs.\n",
        "**Tried on the new oven:** it bakes.\n",
        "**Done:** I tried and failed to find gas.\n",
        "",
    ] {
        assert_eq!(tried(none), [""; 0], "{none}");
    }
    for some in ["None of the ovens helped.", "Nothing but gas helps."] {
        assert_eq!(tried(&format!("**Tried and failed:** {some}\n")), [some]);
    }
}
