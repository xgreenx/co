// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// A kit whose code calls back whoever inherits it.
abstract contract Kit {
    function upgrade(address to) public virtual {
        _allow(to);
    }

    function version() external pure returns (uint256) {
        return 1;
    }

    function _allow(address to) internal virtual;

    function _move(uint256 amount) internal {
        _before(amount);
    }

    function _before(uint256 amount) internal virtual {}
}
