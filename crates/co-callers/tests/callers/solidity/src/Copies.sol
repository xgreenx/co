// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// Two entries carry the same steps, with other names for what they take, and one of `Chest` does too.
contract Vault {
    mapping(address => uint256) public held;
    uint256 public total;
    uint256 public moves;

    event Moved(address indexed who, uint256 amount, uint256 total);

    error Nothing();
    error TooMuch(uint256 held);

    function take(uint256 amount) external {
        if (amount == 0) revert Nothing();
        uint256 mine = held[msg.sender];
        if (mine < amount) revert TooMuch(mine);
        held[msg.sender] = mine - amount;
        total -= amount;
        moves += 1;
        emit Moved(msg.sender, amount, total);
    }

    function burn(uint256 value) external {
        if (value == 0) revert Nothing();
        uint256 own = held[msg.sender];
        if (own < value) revert TooMuch(own);
        held[msg.sender] = own - value;
        total -= value;
        moves += 1;
        emit Moved(msg.sender, value, total);
    }
}

/// A third entry of the same steps, in another contract.
contract Chest {
    mapping(address => uint256) public held;
    uint256 public total;
    uint256 public moves;

    event Moved(address indexed who, uint256 amount, uint256 total);

    error Nothing();
    error TooMuch(uint256 held);

    function spend(uint256 sum) external {
        if (sum == 0) revert Nothing();
        uint256 left = held[msg.sender];
        if (left < sum) revert TooMuch(left);
        held[msg.sender] = left - sum;
        total -= sum;
        moves += 1;
        emit Moved(msg.sender, sum, total);
    }
}

/// The two ways of a token look alike and move the amount the other way round.
contract Ledger {
    mapping(address => uint256) public balance;
    mapping(address => mapping(address => uint256)) public allowed;

    event Transfer(address indexed from, address indexed to, uint256 amount);

    function transfer(address to, uint256 amount) external returns (bool) {
        balance[msg.sender] -= amount;
        unchecked {
            balance[to] += amount;
        }
        emit Transfer(msg.sender, to, amount);
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        uint256 left = allowed[from][msg.sender];
        if (left != type(uint256).max) allowed[from][msg.sender] = left - amount;
        balance[from] -= amount;
        unchecked {
            balance[to] += amount;
        }
        emit Transfer(from, to, amount);
        return true;
    }
}

/// One gives both of its counters the same name, and writes the type of its sum in short.
contract Sums {
    function sums(uint256[] calldata list) external pure returns (uint sum) {
        for (uint256 i = 1; i < list.length; ++i) {
            sum += list[i] * i;
        }
        for (uint256 i = 2; i < list.length; ++i) {
            sum ^= list[i] + i;
        }
    }

    function totals(uint256[] calldata rows) external pure returns (uint256 total) {
        for (uint256 at = 1; at < rows.length; ++at) {
            total += rows[at] * at;
        }
        for (uint256 row = 2; row < rows.length; ++row) {
            total ^= rows[row] + row;
        }
    }
}
