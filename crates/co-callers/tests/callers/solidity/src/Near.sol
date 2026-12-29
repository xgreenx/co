// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// Pairs of functions that look alike and do not do the same.
contract Near {
    mapping(uint256 => uint256) internal kept;
    uint256 internal count;

    event Kept(uint256 at, uint256 value);

    function castSmall(uint256 at, uint256 value) external {
        uint256 cut = uint128(value);
        kept[at] = cut + kept[at + 1];
        count += cut * 3;
        emit Kept(at, cut);
    }

    function castLarge(uint256 at, uint256 value) external {
        uint256 cut = uint160(value);
        kept[at] = cut + kept[at + 1];
        count += cut * 3;
        emit Kept(at, cut);
    }

    function marksOne(uint256 at, uint256 value) external {
        bytes32 mark = keccak256(abi.encodePacked(hex"ff01", value));
        kept[at] = uint256(mark) + kept[at + 1];
        count += value * 3;
        emit Kept(at, value);
    }

    function marksTwo(uint256 at, uint256 value) external {
        bytes32 mark = keccak256(abi.encodePacked(hex"ff02", value));
        kept[at] = uint256(mark) + kept[at + 1];
        count += value * 3;
        emit Kept(at, value);
    }

    function countsFirst(uint256 at, uint256 value) external {
        uint256 now_ = ++count;
        kept[at] = now_ + kept[at + 1];
        count += value * 3;
        emit Kept(at, now_);
    }

    function countsLast(uint256 at, uint256 value) external {
        uint256 now_ = count++;
        kept[at] = now_ + kept[at + 1];
        count += value * 3;
        emit Kept(at, now_);
    }

    function high(uint256 at, uint256 value) external {
        assembly ("memory-safe") {
            value := shr(128, value)
        }
        kept[at] = value + kept[at + 1];
        count += value * 3;
        emit Kept(at, value);
    }

    function low(uint256 at, uint256 value) external {
        assembly ("memory-safe") {
            value := and(value, 0xffffffffffffffffffffffffffffffff)
        }
        kept[at] = value + kept[at + 1];
        count += value * 3;
        emit Kept(at, value);
    }

    function left(uint256 at) external {
        (uint256 half,) = _halves(at);
        kept[at] = half + kept[at + 1];
        count += half * 3;
        emit Kept(at, half);
    }

    function right(uint256 at) external {
        (, uint256 half) = _halves(at);
        kept[at] = half + kept[at + 1];
        count += half * 3;
        emit Kept(at, half);
    }

    /// One copies the list, and the other reads it where it lies.
    function sumsCopied(uint256[] memory list) public pure returns (uint256 all) {
        for (uint256 i; i < list.length; ++i) {
            all = all * 31 + list[i];
            if (all > 1e30) all = all % 1e30;
        }
    }

    function sumsGiven(uint256[] calldata list) public pure returns (uint256 all) {
        for (uint256 i; i < list.length; ++i) {
            all = all * 31 + list[i];
            if (all > 1e30) all = all % 1e30;
        }
    }

    function wide(uint256 at, uint256 value) external {
        uint256 one = kept[at];
        unchecked {
            one = one * 31 + 7;
        }
        kept[at] = one + kept[at + 1];
        count += value * 3;
    }

    function narrow(uint128 at, uint256 value) external {
        uint256 one = kept[at];
        unchecked {
            one = one * 31 + 7;
        }
        kept[at] = one + kept[at + 1];
        count += value * 3;
    }

    /// One counts on with its own variable, and the other with that around it.
    function countsOn(uint256[] calldata list) external pure returns (uint256 all) {
        uint256 last = 1;
        for (uint256 i; i < list.length; ++i) {
            all = all * 31 + list[i] * last;
            last = list[i] + i;
        }
    }

    function countsBack(uint256[] calldata list) external pure returns (uint256 all) {
        uint256 last = 1;
        for (uint256 i; i < list.length; ++i) {
            all = all * 31 + list[i] * i;
            last = list[i] + last;
        }
    }

    function _halves(uint256 of_) private pure returns (uint256, uint256) {
        return (of_ >> 128, uint128(of_));
    }
}

/// `Loops.sol` has its value too.
contract Seeds {
    uint256 public constant SEED = 0x5eed5eed;
}
