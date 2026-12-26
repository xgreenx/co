// SPDX-License-Identifier: MIT
pragma solidity 0.8.33;

interface IToken {
    function transfer(address to, uint256 amount) external returns (bool);
    function transferFrom(address from, address to, uint256 amount) external returns (bool);
}

contract Open {
    mapping(address => uint256) public held;
    IToken public token;

    function call(address to) external { to.call(""); }
    function callForData(address to) external returns (bytes memory data) { (, data) = to.call(""); }
    function transfer(address to) external { token.transfer(to, 1); }
    function delegate(address to) external { _run(to); }
    function end() external { selfdestruct(payable(msg.sender)); }
    function signer(address owner) external view { require(tx.origin == owner); }
    function value(address[] calldata who) external payable { for (uint256 i; i < who.length; ++i) _add(who[i]); }
    function pull(address from) external { require(token.transferFrom(from, address(this), 1)); }
    function chance() external view returns (uint256) { return uint256(keccak256(abi.encode(block.timestamp))) % 10; }
    function packed(string calldata a, string calldata b) external pure returns (bytes32) { return keccak256(abi.encodePacked(a, b)); }

    function _run(address to) private { (bool ok,) = to.delegatecall(""); require(ok); }
    function _add(address who) private { held[who] += msg.value; }
}

contract Closed {
    mapping(address => uint256) public held;
    mapping(address => mapping(address => bool)) public allowed;
    IToken public token;
    address public code;

    function call(address to) external { (bool ok,) = to.call(""); require(ok); }
    function transfer(address to) external { require(token.transfer(to, 1)); }
    function delegate() external { (bool ok,) = code.delegatecall(""); require(ok); }
    function signer() external view { require(tx.origin == msg.sender); }
    function value(address who) external payable { held[who] += msg.value; }
    function pull() external { _pull(msg.sender); }
    function pullAllowed(address from) external { require(allowed[from][msg.sender]); _pull(from); }
    function chance() external view returns (uint256) { return block.timestamp % 1 days; }
    function packed(string calldata a, uint256 b) external pure returns (bytes32) { return keccak256(abi.encodePacked("a", a, b)); }

    function packedTag(uint256 kind, string calldata a) external pure returns (bytes32) { return _packed(_tag(kind), a); }

    function _tag(uint256 kind) private pure returns (string memory) { if (kind == 1) return "one"; return "other"; }
    function _packed(string memory tag, string calldata a) private pure returns (bytes32) { return keccak256(abi.encodePacked(tag, a)); }
    function _pull(address from) private { require(token.transferFrom(from, address(this), 1)); }
}
