// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

enum Step {
    Open,
    Paid,
    Sent,
    Back
}

/// What an order costs by its step: a chain of branches where a table by step would do.
contract Costs {
    function chained(Step step) external pure returns (uint256 cost) {
        if (step == Step.Open) {
            cost = 11;
        } else if (step == Step.Paid) {
            cost = 13;
        } else if (step == Step.Sent) {
            cost = 17;
        }
    }

    function sideBySide(Step step) external pure returns (uint256) {
        if (step == Step.Open) return 19;
        if (step == Step.Paid) return 23;
        if (step == Step.Sent) return 29;
        return 31;
    }
}

/// Branches that no table could take the place of.
contract Ladders {
    uint256 internal count;

    error TooFar(uint256 far);

    function _next() private returns (uint256) {
        return ++count;
    }

    /// Each bit adds its own factor, as in a price by tick.
    function byBit(uint256 tick) external pure returns (uint256 price) {
        price = 1 << 128;
        if (tick & 0x1 != 0) price = (price * 0xfffcb933bd6fad37aa2d162d1a594001) >> 128;
        if (tick & 0x2 != 0) price = (price * 0xfff97272373d413259a46990580e213a) >> 128;
        if (tick & 0x4 != 0) price = (price * 0xfff2e50f5f656932ef12357cf3c7fdcc) >> 128;
        if (tick & 0x8 != 0) price = (price * 0xffe5caca7e10e4e61c3624eaa0941cd0) >> 128;
    }

    function byBound(uint256 far) external pure returns (uint256) {
        if (far < 37) return 41;
        if (far < 43) return 47;
        if (far < 53) return 59;
        revert TooFar(far);
    }

    function twoOfThem(Step step) external pure returns (uint256) {
        if (step == Step.Open) return 61;
        if (step == Step.Paid) return 67;
        return 71;
    }

    /// Each call gives the next answer.
    function byCall() external returns (uint256) {
        if (_next() == 1) return 97;
        if (_next() == 2) return 101;
        if (_next() == 3) return 103;
        return 107;
    }

    /// One step leads into the next, in one call.
    function through(Step step) external pure returns (Step) {
        if (step == Step.Open) step = Step.Paid;
        if (step == Step.Paid) step = Step.Sent;
        if (step == Step.Sent) step = Step.Back;
        return step;
    }

    /// Each asks about a value of its own.
    function apart(Step one, Step two, Step three) external pure returns (uint256) {
        if (one == Step.Open) return 73;
        if (two == Step.Open) return 79;
        if (three == Step.Open) return 83;
        return 89;
    }
}
