// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// The same three branches in two functions: a fourth ship has to be added to both.
contract Harbour {
    bytes32 internal constant FERRY = keccak256("ferry");
    bytes32 internal constant BARGE = keccak256("barge");
    bytes32 internal constant YACHT = keccak256("yacht");

    error Unknown(bytes32 ship);

    function crew(bytes32 ship) external pure returns (uint256) {
        if (ship == FERRY) return 12;
        if (ship == BARGE) return 4;
        if (ship == YACHT) return 2;
        revert Unknown(ship);
    }

    function draught(bytes32 kind) external pure returns (uint256) {
        if (YACHT == kind) {
            return 3;
        } else if (kind == FERRY || (kind == BARGE)) {
            return 6;
        }
        return 0;
    }

    function berth(bytes32 kind) external pure returns (uint256) {
        if (kind == BARGE) {
            return 90;
        } else if (kind == YACHT) {
            return 20;
        } else if (kind == FERRY) {
            return 60;
        }
        revert Unknown(kind);
    }
}

/// Each branch refuses with an error of its own, and stands once.
contract Lock {
    enum Fault {
        None,
        Low,
        High,
        Shut
    }

    error Low();
    error High(uint256 level);
    error Shut();

    function check(Fault fault, uint256 level) external pure {
        if (fault == Fault.None) {
            return;
        } else if (fault == Fault.Low) {
            revert Low();
        } else if (fault == Fault.High) {
            revert High(level);
        } else if (fault == Fault.Shut) {
            revert Shut();
        }
    }

    /// Two of its cases alone, and others beside them.
    function opens(Fault fault, uint256 level) external pure returns (bool) {
        if (fault == Fault.None) return true;
        if (fault == Fault.Low) return false;
        return level > 3;
    }
}

/// The kinds are fixed from outside, and each is kept in a way of its own: the branches repeat all the same.
contract Moorings {
    uint256 internal constant BUOY = 1;
    uint256 internal constant QUAY = 2;
    uint256 internal constant CRANE = 3;

    mapping(address => bool) internal buoys;
    mapping(address => uint256) internal quays;
    mapping(bytes4 => address) internal cranes;

    function add(uint256 kind, address at) external {
        if (kind == BUOY) {
            buoys[at] = true;
        } else if (kind == QUAY) {
            quays[at] = block.number;
        } else if (kind == CRANE) {
            cranes[bytes4(msg.data)] = at;
        }
    }

    function has(uint256 kind, address at) external view returns (bool) {
        if (kind == BUOY) return buoys[at];
        if (kind == QUAY) return quays[at] > 0;
        if (kind == CRANE) return cranes[bytes4(msg.data)] == at;
        return false;
    }
}
