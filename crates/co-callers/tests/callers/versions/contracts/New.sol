// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import "./Fees.sol";

contract New is Fees {
    function sell(uint256 price) external pure returns (uint256) {
        return price - current(price);
    }
}
