//! `SolidityPath`: what a file of Solidity is for.

use co_core::SolidityPath as _;

/// Breaks: forget one of the folders or endings; take a file's own name for a folder's; or ask about a library's file.
#[test]
fn a_file_of_solidity_tells_by_its_path_whether_it_is_deployed() {
    for deployed in [
        "Gate.sol",
        "src/Gate.sol",
        "src/test.sol",
        "src/latest/Gate.sol",
        "src/fixtures.sol",
        "crates/gate/contracts/Gate.sol",
    ] {
        assert!(deployed.is_deployed(), "{deployed}");
        assert!(!deployed.is_beside_deployed(), "{deployed}");
    }
    for beside in [
        "e2e/Gate.sol",
        "src/mocks/Gate.sol",
        "src/fixtures/Gate.sol",
        "crates/gate-fixtures/contracts/Token.sol",
        "crates/gate_fixtures/contracts/Token.sol",
        "script/Gate.sol",
        "src/scripts/Gate.sol",
        "test/Gate.sol",
        "src/tests/Gate.sol",
        "src/Gate.t.sol",
        "src/Gate.s.sol",
        "src/Gate.test.sol",
        "src/Gate.spec.sol",
    ] {
        assert!(beside.is_beside_deployed(), "{beside}");
        assert!(!beside.is_deployed(), "{beside}");
    }
    for others in ["lib/Gate.sol", "node_modules/gate/Gate.sol"] {
        assert!(!others.is_deployed(), "{others}");
        assert!(!others.is_beside_deployed(), "{others}");
    }
    for other in ["src/gate.rs", "test/gate.ts"] {
        assert!(!other.is_solidity() && !other.is_deployed(), "{other}");
        assert!(!other.is_beside_deployed(), "{other}");
    }
}
