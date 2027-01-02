What a check can be asked today, of Rust alone, each with an example that runs on the code of `co`:

Who reaches a place:
```text
check an index is read where the indexes are kept
find  call of Index::read
must  in crates/co-callers/
```
What ran before it, or runs behind it:
```text
check a file takes its name only once it was written
find  call of fs::rename
must  after call of fs::write or after call of File::sync_all
```
Whether a failure is lost:
```text
check a file that was not deleted is told
find  call of fs::remove_file
must  not result lost
```
Whether a case is forgotten:
```text
check each way in which a build stands is told apart
find  match on Pointing
must  names every case
```
Whether something runs in a loop:
```text
check no program starts once for each of a list
find  call of std::process::Command::new
must  not in a loop
```
Where an argument comes from:
```text
check a started program gets an environment that we made
find  call of run::Command::env
must  arg env from call of Env::*
```

An async function counts as run where an `.await` waits for it, so each of these is followed through an `.await` too.

What it can't tell: what a future does that is handed on, as to a `spawn`, or runs beside another, as in a `select!`; whether two calls are about the same thing, whether a value or a text is right, and anything of TypeScript or Solidity.

A check has one line `find`, any number of lines `where`, which all have to hold for a place that is meant, and one or
more lines `must`. A name is the end of a path, `*` in it stands for any one name, and a name that the code has not is
refused. A step is `call of F`, `make of T`, `set of T.f` or `read of T.f`, the same wherever it stands.

Several steps with `or` between them count as one: `after call of F or call of G gave Ok` asks that each way did the one or the
other, and came through that case of it. A list gives such steps a name, which then stands wherever a step does, and behind
`in` where all of them are calls:
```text
group lasting write
call of fs::write or call of fs::rename
set of Store.tip
```
A group may hold one above it. The answer names what each group stands for. A name in the list that the code has not is told
with its group, and a no that rests on it is not known; a group of which the code has nothing is refused.

| Places | |
|---|---|
| a step | each place that does it; a function that is handed on counts as called |
| `way out of F` | each place that sets what a function answers |
| `match on E` | each place that branches by an enum of ours |
| `fn F` | the function itself; of a trait's function each one that stands for it |

| Asked | Every way … |
|---|---|
| `after <step>` | … to the place has done the step: that it ran, not how it ended, nor for what |
| `after call of F gave Ok` | … came through that case of its answer: `Ok`, `Err`, `None`, `true`, `Ok(true)`, a variant |
| `then <step>` | … from the place onwards does it; one that fails early counts too |
| `in F`, `in crates/x/` | … comes through the function; the place lies in that folder |
| `in a loop` | … runs in a loop; of a way out: it leaves one |
| `arg A from <source>` | … makes the argument or the field `A`, by its name or its number from 1, of that in all its parts: a step, `const C` or `a fixed value`. A named constant counts by its name and by its value, and so does the same value written out, where the constant is of ours and one number or text |
| `an error` | the way out is a failure |
| `result lost`, `result handed on` | the failure in the call's answer is dropped or replaced; it goes to the caller |
| `names every case`, `names every case of E` | the branch leaves none to the rest; the function names each |
| `reads every field of T` | the function reads each |

A case is followed through a `?`, a `match`, `is_ok` and their like, and into functions of ours: one that answers `Ok` only
where `F` gave its case stands for `F` by its own `Ok`.

`not` before one asks that no way does it, and `maybe` that one does. `or` stands between two in one line: steps before
a place and `in F` are joined on each way, others are read apart. `here` behind `after` or `then` leaves out whatever
runs the function. A value of which only a part is from there is a no for `not`, and is not known otherwise.

An answer is followed into a tuple, a struct and a variant, and into functions of ours. A borrow of it, a copy and what
`is_ok`, `==` and their like say of it have to be looked at on each way too; one on which a log line is switched off is a
way. What is put into a list that the function made, taken by a closure or given to a function that no rule is about is
not known.
