// SPDX-License-Identifier: MIT
pragma solidity 0.8.33;

abstract contract Own {
    address internal owner = msg.sender;
    uint256 internal calls;
    bool private busy;

    modifier onlyOwner() {
        _onlyOwner();
        _;
    }
    modifier counted() { calls++; _; }
    modifier locked() { require(!busy); busy = true; _; busy = false; }
    modifier written() { require(owner != address(0)); _; }

    function _onlyOwner() internal view { require(msg.sender == owner); }
}
