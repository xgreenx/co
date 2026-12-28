// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Kit} from "kit/Kit.sol";
import {Base, Right} from "./Diamond.sol";

/// Two contracts answer in their own way what the kit calls back here.
abstract contract Till is Kit {
    function close() external {
        Kit._move(1);
    }

    function _allow(address) internal override {}
}

contract Day is Till {
    function _before(uint256 amount) internal pure override {
        require(amount > 2);
    }
}

contract Night is Till {
    function _before(uint256 amount) internal pure override {
        require(amount > 3);
    }
}

abstract contract Low is Base {
    function count() internal virtual override {
        steps += 5;
        super.count();
    }
}

/// `Right` stands above another contract here than in `Both`.
contract Other is Low, Right {
    function count() internal override(Low, Right) {
        super.count();
    }
}

contract Pair {
    uint256 internal sum;

    function add() external {
        _add(1); _add(2);
    }

    function _add(uint256 one) private {
        sum += one;
    }
}

/// It has the four bytes of `IRoots.root`, and nobody deploys or inherits it.
abstract contract Bare {
    function root() external view virtual returns (uint256);
}
