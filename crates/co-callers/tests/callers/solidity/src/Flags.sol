// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

/// One state kept as three flags: started and ended at once can be written down.
contract Sale {
    bool public started;
    bool public paused;
    bool public ended;

    function start() external {
        require(!started && !ended);
        started = true;
        paused = false;
    }

    function pause() external {
        require(started && !paused);
        paused = true;
        started = false;
    }

    function end() external {
        require(started || paused);
        started = false;
        paused = false;
        ended = true;
    }
}

/// Settings that have nothing to do with each other.
contract Terms {
    bool public givesDiscount;
    bool public takesTips;
    bool public shipsAbroad;

    function setDiscount(bool on) external {
        givesDiscount = on;
    }

    function setTips(bool on) external {
        takesTips = on;
    }

    function setAbroad(bool on) external {
        shipsAbroad = on;
    }
}

/// The same state as one value.
contract Auction {
    enum Phase {
        Waiting,
        Running,
        Paused,
        Ended
    }

    Phase public phase;

    function start() external {
        require(phase == Phase.Waiting);
        phase = Phase.Running;
    }
}

/// Of two flags only one can hold, as whoever asks for its state reads.
contract Votes {
    struct Vote {
        bool canceled;
        bool executed;
        uint256 ends;
    }

    enum Stands {
        Open,
        Canceled,
        Executed
    }

    mapping(uint256 => Vote) internal votes;

    function stands(uint256 id) external view returns (Stands) {
        Vote storage vote = votes[id];
        if (vote.canceled) return Stands.Canceled;
        if (vote.executed) return Stands.Executed;
        return Stands.Open;
    }
}

/// Both may hold at once: each has its own check, and its own work.
contract Market {
    struct Rules {
        bool isActive;
        bool isFrozen;
        bool movesLow;
        bool movesHigh;
    }

    Rules internal rules;
    uint256 internal moved;

    function buy() external {
        require(rules.isActive);
        require(!rules.isFrozen);
        if (rules.movesLow) {
            moved += 1;
        }
        if (rules.movesHigh) {
            moved += 2;
        }
    }
}
