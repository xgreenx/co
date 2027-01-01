// SPDX-License-Identifier: MIT
pragma solidity >=0.8.0;

contract Fees {
    function current(uint256 price) internal pure returns (uint256) {
        return price / 100;
    }

    function former(uint256 price) internal pure returns (uint256) {
        return price / 50;
    }

    function lost(uint256 price) internal pure returns (uint256) {
        return price / 10;
    }
}
