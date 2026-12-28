// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

interface IPrice {
    function price(address of_) external view returns (uint256);
    function prices(address[] calldata of_) external view returns (uint256[] memory);
}

/// Anybody lengthens its lists, and then every call that walks one costs more.
contract Crowd {
    address[] public members;
    address[] public banned;
    mapping(address => uint256) public paid;
    IPrice public immutable feed;

    constructor(IPrice from) {
        feed = from;
    }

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

    /// A call for each, though the feed answers for all at once.
    function worth(address[] calldata tokens) external view returns (uint256 all) {
        for (uint256 i; i < tokens.length; ++i) {
            all += feed.price(tokens[i]);
        }
    }
}

/// Loops with an end that nobody outside can move.
contract Bounded {
    uint256 internal constant SIDE = 3;
    address public immutable owner = msg.sender;
    address[] internal keepers;
    address[] internal guests;
    mapping(address => uint256[]) internal notes;
    uint256 internal all_;
    IPrice public immutable feed;

    constructor(IPrice from, address[] memory first) {
        feed = from;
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

    function worth(address[] calldata tokens) external view returns (uint256 all) {
        uint256[] memory each = feed.prices(tokens);
        for (uint256 i; i < each.length; ++i) {
            all += each[i];
        }
    }
}
