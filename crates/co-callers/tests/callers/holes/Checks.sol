// SPDX-License-Identifier: MIT
pragma solidity 0.8.33;

abstract contract Owned {
    address public owner;
    modifier onlyOwner() { if (msg.sender != owner) revert(); _; }
    function setOwner(address next) external onlyOwner { owner = next; }
}

/// Its fields stand in a struct at a fixed slot, and its check in a function below.
contract Shop is Owned {
    struct Prices { uint256 fee; uint16 share; uint16[] discounts; address treasury; bool paused; }

    function allowDiscount(uint16 bps) external onlyOwner { _valid(_s(), bps); _s().discounts.push(bps); }
    function setFee(uint256 fee) external onlyOwner { _s().fee = fee; }
    function setShare(uint16 share) external onlyOwner { _setShare(share); }
    function setTreasury(address treasury) external onlyOwner { _s().treasury = treasury; }

    function _setShare(uint16 share) private { _s().share = share; }
    function _valid(Prices storage $, uint16 bps) private view {
        uint256 price = _times($.fee, bps) / 10_000;
        if (price == 0) revert();
        if (price * $.share / 10_000 == 0) revert();
    }
    function _times(uint256 a, uint256 b) private pure returns (uint256 c) { assembly { c := mul(a, b) } }
    function _s() private pure returns (Prices storage $) { assembly { $.slot := 7 } }
}

/// The setter looks again at what was stored under the check.
contract Careful is Owned {
    uint256 public fee;
    uint256 public discount;

    function setDiscount(uint256 next) external onlyOwner { require(next < fee); discount = next; }
    function setFee(uint256 next) external onlyOwner { require(discount < next); fee = next; }
}

/// What anybody stores under the owner's settings, a pause, and a check of the caller ask for nothing.
contract Usual is Owned {
    uint256 public price;
    bool public paused;
    uint256 public limit;
    mapping(address => uint256) public held;

    function buy(uint256 paid) external { require(paid >= price); held[msg.sender] = paid; }
    function setPrice(uint256 next) external onlyOwner { price = next; }
    function setLimit(uint256 next) external onlyOwner { require(!paused); limit = next; }
    function pause(bool on) external onlyOwner { paused = on; }
}
