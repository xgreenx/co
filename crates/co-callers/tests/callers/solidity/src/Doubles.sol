// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// The whole of a share has the same name in two contracts.
contract Fees {
    uint256 internal constant WHOLE = 10_000;

    function fee(uint256 amount) external pure returns (uint256) {
        return amount * 97 / WHOLE;
    }
}

contract Tips {
    uint256 internal constant _WHOLE = 10_000;

    function tip(uint256 amount) external pure returns (uint256) {
        return amount * 101 / _WHOLE;
    }
}

/// One hash under two names.
contract Roles {
    bytes32 internal constant KEEPER = keccak256("shop.keeper");

    function keeps(bytes32 role) external pure returns (bool) {
        return role == KEEPER;
    }
}

contract Doors {
    bytes32 internal constant OPENER = keccak256("shop.keeper");

    function opens(bytes32 role) external pure returns (bool) {
        return role == OPENER;
    }
}

/// Two numbers that are equal by chance, and one that is worked out of another.
contract Plain {
    uint256 internal constant MOST = 7_777;
    uint256 internal constant BLOCKS = 7_777;
    uint256 internal constant TWICE = MOST * 2;

    function sum() external pure returns (uint256) {
        return BLOCKS + TWICE;
    }

    function half(uint256 amount) external pure returns (uint256) {
        return amount / 2;
    }

    function quarter(uint256 amount) external pure returns (uint256) {
        return amount / 2 / 2;
    }

    function above(uint256 amount) external pure returns (bool) {
        return amount > MOST;
    }

    function under(uint256 amount) external pure returns (uint256) {
        return MOST - amount;
    }

    function once(uint256 amount) external pure returns (uint256) {
        return amount * 8_191;
    }
}

/// Bytes and texts that are too short to say one thing.
contract Codes {
    bytes1 internal constant FIRST = 0x01;
    bytes internal constant NAME = "id";

    function starts(bytes1 with) external pure returns (bool) {
        return with == FIRST || with == NAME[0];
    }
}

contract Marks {
    bytes1 internal constant PRESENT = 0x01;
    bytes internal constant FIELD = "id";

    function has(bytes1 mark) external pure returns (bool) {
        return mark == PRESENT || mark == FIELD[0];
    }
}

/// Two contracts that are deployed apart answer with the value that a standard sets: each must hold it.
contract FirstToken {
    function supportsInterface(bytes4 id) external pure returns (bool) {
        return id == 0x80ac58cd;
    }
}

contract SecondToken {
    function supportsInterface(bytes4 id) external pure returns (bool) {
        return id == 0x80ac58cd;
    }
}
