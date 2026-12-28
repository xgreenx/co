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

/// The cases are members of an enum: two in one branch, one that stands left, and in another order the second time.
contract Berths {
    enum Kind {
        Quay,
        Buoy,
        Crane,
        Raft
    }

    function fee(Kind kind) external pure returns (uint256) {
        if (kind == Kind.Quay) return 51;
        if (Kind.Buoy == kind) return 52;
        if (kind == Kind.Crane || kind == Kind.Raft) return 53;
        return 0;
    }

    function depth(Kind kind) external pure returns (uint256) {
        if (kind == Kind.Raft) return 61;
        if (kind == Kind.Crane) return 62;
        if (kind == Kind.Buoy) return 63;
        if (kind == Kind.Quay) return 64;
        return 0;
    }

    /// Its last branch asks about two values, so that no more than two are asked about one.
    function moves(Kind kind, Kind next) external pure returns (uint256) {
        if (kind == Kind.Quay) return 71;
        if (kind == Kind.Buoy) return 72;
        if (kind == Kind.Crane || next == Kind.Raft) return 73;
        return 0;
    }
}

/// The cases are numbers that are written out.
contract Tides {
    function height(uint256 hour) external pure returns (uint256) {
        if (hour == 6) return 81;
        if (hour == 12) return 82;
        if (hour == 18) return 83;
        return 0;
    }

    function speed(uint256 at) external pure returns (uint256) {
        if (at == 6) return 91;
        if (at == 12) return 92;
        if (at == 18) return 93;
        return 0;
    }

    /// The same branches twice in one function, and in no other.
    function turns(uint256 day) external pure returns (uint256 sum) {
        if (day == 1) sum = 101;
        if (day == 2) sum = 102;
        if (day == 3) sum = 103;
        sum *= 2;
        if (day == 1) sum += 111;
        if (day == 2) sum += 112;
        if (day == 3) sum += 113;
    }
}
