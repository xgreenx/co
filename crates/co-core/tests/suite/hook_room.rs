//! The room of one hook's output, counted as Claude Code counts it.

use co_core::HookRoom;

/// Break: count `char`s; the last text, 10,000 units in 5,000 characters, leaves room it does not have.
#[test]
fn a_hook_s_output_holds_ten_thousand_utf_16_units() {
    let mut room = HookRoom::hook();
    assert!(!room.take(&"é".repeat(10_001)));
    assert!(
        room.take(&"é".repeat(10_000)),
        "a text that did not fit takes nothing"
    );
    assert!(!room.take("a"));

    let mut room = HookRoom::hook();
    assert!(room.take(&"🔒".repeat(5_000)));
    assert!(!room.take("a"));
}
