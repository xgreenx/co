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
                  - **Promised:** a cake.\n- Bread.\n";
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
    ] {
        assert_eq!(tried(one), ["gas, no pipe."], "{one}");
    }
}

/// Break: make a draft of the word that there was nothing, or of a summary without the part.
#[test]
fn nothing_tried_is_no_entry() {
    for none in [
        "**Tried and failed:** nothing.\n- **Promised:** a cake.\n",
        "- **Tried and failed:** none so far.\n",
        "**Done:** I tried and failed to find gas.\n",
        "",
    ] {
        assert_eq!(tried(none), [""; 0], "{none}");
    }
}
