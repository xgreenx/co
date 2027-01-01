// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Near} from "./Near.sol";
import {Ledger, Vault as Safe} from "./Copies.sol";

contract Takes {
    Near public immutable near = new Near();
}
