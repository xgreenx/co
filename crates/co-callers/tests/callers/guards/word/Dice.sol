// SPDX-License-Identifier: MIT
pragma solidity >=0.8.0;

contract Dice {
    function roll() external view returns (uint256) {
        return block.difficulty % 6;
    }
}
