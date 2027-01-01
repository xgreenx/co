// SPDX-License-Identifier: MIT
pragma solidity >=0.8.0;

contract Drum {
    function turn() external view returns (uint256 to) {
        assembly {
            to := mod(difficulty(), 6)
        }
    }
}
