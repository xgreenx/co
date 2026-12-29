// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// Anybody lengthens its lists, and then every call that walks one costs more.
contract Crowd {
    address[] public members;
    address[] public banned;
    mapping(address => uint256) public paid;

    function join() external {
        members.push(msg.sender);
    }

    function report(address who) external {
        banned.push(who);
    }

    /// A walk over an open list in a call that costs gas.
    function pay() external {
        for (uint256 i; i < members.length; ++i) {
            paid[members[i]] += 1;
        }
    }

    /// Its caller says where the walk ends.
    function forgive(uint256 most) external {
        for (uint256 i; i < members.length && i < most; ++i) {
            paid[members[i]] = 0;
        }
    }

    /// Asked from outside the chain, where gas costs nothing.
    function sum() external view returns (uint256 all) {
        for (uint256 i; i < members.length; ++i) {
            all += uint160(members[i]);
        }
    }

    /// Each member is looked for in the same list again.
    function twice() external view returns (uint256 same) {
        for (uint256 i; i < members.length; ++i) {
            for (uint256 j = i + 1; j < members.length; ++j) {
                if (members[i] == members[j]) same += 1;
            }
        }
    }
}

/// Loops with an end that nobody outside can move.
contract Bounded {
    uint256 internal constant SIDE = 3;
    address public immutable owner = msg.sender;
    address[] internal keepers;
    address[] internal guests;
    address[] internal helpers;
    bool internal isMade;
    mapping(address => uint256[]) internal notes;
    uint256 internal all_;

    constructor(address[] memory first) {
        keepers = first;
    }

    function grid() external pure returns (uint256 all) {
        for (uint256 i; i < SIDE; ++i) {
            for (uint256 j; j < SIDE; ++j) {
                all += i * j;
            }
        }
    }

    function invite(address who) external {
        require(msg.sender == owner);
        guests.push(who);
    }

    /// The owner alone makes the list longer.
    function greet() external {
        for (uint256 i; i < guests.length; ++i) {
            all_ += uint160(guests[i]);
        }
    }

    function note(uint256 one) external {
        notes[msg.sender].push(one);
    }

    /// Whoever writes much pays for it alone.
    function add() external {
        for (uint256 i; i < notes[msg.sender].length; ++i) {
            all_ += notes[msg.sender][i];
        }
    }

    /// Each row has a list of its own.
    function rows(uint256[][] calldata of_) external pure returns (uint256 all) {
        for (uint256 i; i < of_.length; ++i) {
            for (uint256 j; j < of_[i].length; ++j) {
                all += of_[i][j];
            }
        }
    }

    /// The list is as it was when the contract was made.
    function kept() external view returns (uint256 all) {
        for (uint256 i; i < keepers.length; ++i) {
            all += uint160(keepers[i]);
        }
    }

    /// The inner loop moves the outer one on, so each byte is read once.
    function words(bytes calldata text) external pure returns (uint256 all) {
        uint256 at;
        while (at < text.length) {
            while (at < text.length && text[at] != " ") ++at;
            ++at;
            ++all;
        }
    }

    modifier initializer() {
        require(!isMade);
        isMade = true;
        _;
    }

    /// Fills the list once, as a constructor does.
    function initialize(address first) external initializer {
        helpers.push(first);
    }

    function pay() external {
        for (uint256 i; i < helpers.length; ++i) {
            all_ += uint160(helpers[i]);
        }
    }
}

/// `Near.sol` has its value too.
contract Rolls {
    uint256 public constant START = 0x5eed5eed;
}
