// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

interface IAsked {
    function asked() external view returns (uint256);
}

type Price is uint256;

using {addPrice as +} for Price global;

/// Reached by its sign.
function addPrice(Price one, Price two) pure returns (Price) {
    return Price.wrap(Price.unwrap(one) + Price.unwrap(two));
}

library Sums {
    event Told(uint256 sum);

    /// Reached by a `using` alone.
    function plus(uint256 one, uint256 two) internal pure returns (uint256) {
        return one + two;
    }

    /// Reached by a `using` too.
    function tell(uint256 sum) internal {
        emit Told(sum);
    }

    /// Nobody names it.
    function minus(uint256 one, uint256 two) internal pure returns (uint256) {
        return one - two;
    }

    /// Only a test names it.
    function times(uint256 one, uint256 two) internal pure returns (uint256) {
        return one * two;
    }
}

abstract contract Hooked {
    uint256 public steps;

    function step() external {
        _before();
        steps += 1;
    }

    function _before() internal virtual;
}

contract Used is Hooked, IAsked {
    using Sums for uint256;

    uint256 internal seen;
    uint256 private spare;

    bytes32 private constant SLOT = 0x5f3b1c5a7e9d2b4f6a8c0e1d3f5b7a9c2e4d6f8a1b3c5d7e9f0a2b4c6d8e0f13;
    bytes32 private constant GONE = keccak256("used.gone");

    error Closed();
    error Never();

    event Seen(uint256 sum);
    event Forgotten(uint256 sum);
    /// The library emits it, and whoever reads this contract finds it here.
    event Told(uint256 sum);

    struct Pair {
        Price one;
        Price two;
    }

    struct Lonely {
        uint256 one;
    }

    modifier open() {
        _checkOpen();
        _;
    }

    /// Reached by way of the interface.
    function asked() external view returns (uint256) {
        return seen;
    }

    function see(uint256 more) external open {
        seen = seen.plus(more);
        _pick(more > 3 ? _low : _high);
        seen.tell();
    }

    function both(Pair calldata pair) external returns (Price sum) {
        sum = pair.one + pair.two;
        emit Seen(Price.unwrap(sum));
    }

    /// The place has a name that assembly alone reads.
    function raw() external view returns (uint256 value) {
        assembly ("memory-safe") {
            value := sload(SLOT)
        }
    }

    /// Reached by way of the base.
    function _before() internal override {
        seen = 0;
    }

    function _checkOpen() private view {
        if (seen > 5) revert Closed();
    }

    function _pick(function(uint256) internal way) private {
        way(seen);
    }

    /// Both are handed on as values and never called by name.
    function _low(uint256 to) private {
        seen = to;
    }

    function _high(uint256 to) private {
        seen = to + 1;
    }

    /// Nobody calls the first, and the first alone calls the second.
    function _lost() private {
        _lostToo();
    }

    function _lostToo() private {
        seen += 3;
    }
}
