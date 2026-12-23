# acme/station

Records the weather. The README holds the layout.

## Commands

- **Follow:** `pub fn follow` [src/lib.rs:2], then `read(weather, READ_INTERVAL)` [src/lib.rs:4].

## Recipes

### Change the interval

1. Edit `READ_INTERVAL` [src/lib.rs:4].
2. Follow [LT-15] and [D-122].

## Style

- **Reading:** never a broadcast, `there is no broadcast` [src/lib.rs:3].
