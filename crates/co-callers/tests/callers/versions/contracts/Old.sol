// SPDX-License-Identifier: MIT
pragma solidity 0.8.15;

import "./Fees.sol";

contract Old is Fees {
    function sell(uint256 price) external pure returns (uint256) {
        return price - former(price);
    }
}
