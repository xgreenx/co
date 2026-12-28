// SPDX-License-Identifier: MIT
pragma solidity 0.8.33;

import {Own} from "../lib/Own.sol";

interface IToken { function transfer(address to, uint256 amount) external returns (bool); }

contract Vault is Own {
    error Zero();
    error Late(uint256 by);
    uint256 public until;

    modifier open(uint256 spare) virtual { if (block.timestamp + spare > until) revert Late(spare); _; }

    constructor(uint256 end) { if (end == 0) revert Zero(); until = end; }

    function extend(uint256 end) external onlyOwner counted locked written {
        require(end > until, unicode"früher");
        until = end;
    }

    function pay(IToken token, uint256 amount) external open(60) returns (uint256) {
        if (amount == 0) {
            revert Zero();
        } else if (amount > 9) revert Late(amount);
        require(token.transfer(msg.sender, amount));
        if (amount == 7) revert Zero(); else until++;
        revert Zero();
    }

    modifier early() { if (until > 7) _late(until); _; }

    function close(uint256 by) external early {
        if (by > until) _late(by);
        if (by == 1) _may(by);
        if (by == 2) _again(by);
        if (by == 3) _either(by);
        if (by == 4) _both(by);
        until = by;
    }

    function _late(uint256 by) private pure {
        if (by > 8) revert Late(by);
        _zero();
    }

    function _zero() private pure { revert Zero(); }

    function _may(uint256 by) private pure {
        if (by > 5) return;
        revert Late(by);
    }

    function _again(uint256 by) private pure { _again(by); }

    function _either(uint256 by) private pure {
        if (by > 6) { revert Late(by); } else { by--; }
    }

    function _both(uint256 by) private pure {
        if (by > 7) { _late(by); } else { _zero(); }
    }
}

struct Kept { uint256 sum; }

function kept(mapping(uint256 => Kept) storage all, uint256 id) view returns (Kept storage one) {
    if (id > 0) one = all[id]; else { revert(); }
}

function half(uint256 all) pure returns (uint256) {
    if (all % 2 == 1) revert();
    return all / 2;
}

contract Door {
    modifier shut() virtual { if (msg.sender == address(0)) revert(); _; }
    function go() external shut {}
}

contract Gate is Door {
    modifier shut() override { if (msg.sender == address(1)) revert(); _; }
}

contract Ways {
    uint256 private calls;
    modifier often() { if (calls++ > 9) revert(); _; }
    function go(uint256 by) external often {
        if (by > 7) require(by < 9); else require(by > 3);
    }
    function end(uint256 by) external pure { if (by > 2) _ends(by); }
    function _ends(uint256 by) private pure { if (by > 4) { _none(); } else { _last(by); } }
    function _last(uint256 by) private pure { if (by > 1) _none(); _none(); }
    function _none() private pure { revert(); }
}
