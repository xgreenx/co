//! `TestPath`: which scripts and files of Solidity are tests.

use co_core::TestPath as _;

/// Breaks: forget one of the folders or words; take a part of a word, or a file's own name, for one of them; or take what
/// Foundry calls a test for a script's.
#[test]
fn a_script_and_a_contract_tell_by_their_path_whether_they_are_tests() {
    for test in [
        "e2e/page.ts",
        "src/__tests__/page.tsx",
        "test/page.js",
        "tests/page.mjs",
        "src/page.test.ts",
        "src/page.spec.ts",
        "src/Gate.t.sol",
    ] {
        assert!(test.is_test(), "{test}");
    }
    for other in [
        "contest/page.ts",
        "examples/page.ts",
        "src/latest.ts",
        "src/page.t.ts",
        "src/test.ts",
        "testnet/page.ts",
    ] {
        assert!(!other.is_test(), "{other}");
    }
}
