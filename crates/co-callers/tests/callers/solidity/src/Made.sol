// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

// This file is auto-generated.

/// Two entries carry the same steps, with other names for what they take.
contract MadeVault {
    mapping(address => uint256) public held;
    uint256 public total;
    uint256 public moves;

    event Moved(address indexed who, uint256 amount, uint256 total);

    error Nothing();
    error TooMuch(uint256 held);

    function take(uint256 amount) external {
        if (amount == 0) revert Nothing();
        uint256 mine = held[msg.sender];
        if (mine < amount) revert TooMuch(mine);
        held[msg.sender] = mine - amount;
        total -= amount;
        moves += 1;
        emit Moved(msg.sender, amount, total);
    }

    function burn(uint256 value) external {
        if (value == 0) revert Nothing();
        uint256 own = held[msg.sender];
        if (own < value) revert TooMuch(own);
        held[msg.sender] = own - value;
        total -= value;
        moves += 1;
        emit Moved(msg.sender, value, total);
    }

    error Never();
}
