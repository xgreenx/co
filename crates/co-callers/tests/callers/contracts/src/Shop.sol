// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Kit} from "kit/Kit.sol";

/// Sums that no contract owns.
library Sums {
    function twice(uint256 one) internal pure returns (uint256) {
        return one * 2;
    }

    function shown(uint256 one) external pure returns (uint256) {
        return twice(one);
    }
}

contract Shop is Kit {
    using Sums for uint256;

    struct Order {
        address buyer;
        uint256 amount;
    }

    /// How long an order stands.
    uint256 internal constant GRACE = 3 days;
    uint256 public fee;
    address private immutable OWNER;

    modifier onlyOwner() {
        require(msg.sender == OWNER);
        _;
    }

    constructor(uint256 first) {
        OWNER = msg.sender;
        fee = first;
    }

    /// Pays.
    function pay(
        uint256 amount
    ) external {
        _charge(amount.twice());
        _move(amount);
    }

    function late(uint256 since) external view returns (bool) {
        return since + GRACE < block.timestamp;
    }

    function set(uint256 next) external onlyOwner {
        fee = next;
    }

    function set(uint256 next, uint256 more) external onlyOwner {
        fee = next + more;
    }

    function _charge(uint256 amount) private {
        fee += amount;
    }

    function _allow(address) internal override onlyOwner {}

    function _before(uint256 amount) internal override {
        require(amount > 0);
    }

    receive() external payable {
        _charge(msg.value);
    }

    function place(Order calldata order) external pure returns (bool) {
        return order.amount > 0;
    }
}
