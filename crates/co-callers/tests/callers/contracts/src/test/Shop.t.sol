// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Shop} from "../Shop.sol";

contract ShopTest {
    function testPay() external {
        Shop shop = new Shop(1);
        shop.pay(2);
    }
}
