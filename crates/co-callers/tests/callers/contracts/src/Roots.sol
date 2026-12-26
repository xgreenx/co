// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Shop} from "./Shop.sol";

interface IRoots {
    function root() external view returns (uint256);
}

/// It answers `IRoots` without its name.
contract KeptRoots {
    uint256 public root;
}

contract MadeRoots {
    function root() external view returns (uint256) {
        return made();
    }

    function made() internal view returns (uint256) {
        return block.number;
    }
}

contract Verifier {
    IRoots internal roots;

    function verify() external view returns (uint256) {
        return roots.root();
    }
}

contract Raw {
    function bySelector(address at) external {
        (bool done, ) = at.call(abi.encodeWithSelector(IRoots.root.selector));
        require(done);
    }

    function byText(address at) external {
        (bool done, ) = at.call(abi.encodeWithSignature("late(uint256)", 1));
        require(done);
    }

    function byCall(Shop shop) external pure returns (bytes memory) {
        return abi.encodeCall(shop.pay, (1));
    }

    function build() external returns (address) {
        return address(new Shop(1));
    }

    function code() external pure returns (uint256) {
        return type(Shop).creationCode.length;
    }

    function inYul(bytes memory code_) external returns (address made) {
        assembly {
            made := create2(0, add(code_, 32), mload(code_), 0)
        }
    }
}

function unused() pure returns (uint256) {
    return 1;
}
