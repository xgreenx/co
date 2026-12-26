// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

abstract contract Base {
    uint256 internal steps;

    function tick() external {
        count();
    }

    function count() internal virtual {
        steps += 1;
    }
}

abstract contract Left is Base {
    function count() internal virtual override {
        steps += 2;
        super.count();
    }
}

abstract contract Right is Base {
    function count() internal virtual override {
        steps += 3;
        super.count();
    }
}

contract Both is Left, Right {
    function count() internal override(Left, Right) {
        super.count();
    }
}

abstract contract Named {
    function name() internal view virtual returns (uint256);
}

abstract contract Asks is Named {
    function ask() external view returns (uint256) {
        return name();
    }
}

/// It answers `Asks` and inherits nothing of it.
abstract contract Answers is Named {
    function name() internal view virtual override returns (uint256) {
        return block.number;
    }
}

contract Whole is Asks, Answers {}

/// Nobody deploys a contract with it.
abstract contract Alone {
    function lonely() external pure returns (uint256) {
        return inner();
    }

    function inner() internal pure returns (uint256) {
        return 7;
    }
}
