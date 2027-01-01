// SPDX-License-Identifier: MIT
pragma solidity >=0.8.0;

/// Takes what is paid. No block.difficulty and no prevrandao decides how much.
contract Till {
    struct Game {
        uint256 difficulty;
    }

    Game private subblock;

    function pay(uint256 amount) external {
        if (amount == 0) revert();
        subblock.difficulty = amount;
    }
}
