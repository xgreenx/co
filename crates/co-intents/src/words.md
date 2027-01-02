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
Whether a value comes from outside, as what a function is given by whoever calls it:
```text
check no program that is started is named by an ask
find  call of std::process::Command::new
must  not each arg from each arg of Handler::handle
```
Which type an argument has:
```text
check what names a program is a path or a text
find  call of std::process::Command::new
must  arg 1 is Path or arg 1 is PathBuf or arg 1 is str or arg 1 is String
```
Which places there are, without a line `must`:
```text
check where the code deletes a file
find  call of fs::remove_file
where not in a loop
```
What a change did, by `co check --since <commit>`:
```text
check no new failure is lost in the functions that the change touched
find  call of fs::write
where changed
must  not result lost
```
Whether a value was looked at before its use, or is within a limit:
```text
check a list gets room for a fixed number or for what another list holds
find  call of Vec::with_capacity
must  arg 1 at most a fixed value or arg 1 at most call of Vec::len
```
Where Rust itself may end the program, and who reaches that:
```text
check no divisor is taken unseen
find  crash of division
must  arg divisor compared
```

An async function counts as run where an `.await` waits for it, so each of these is followed through an `.await` too.

What it can't tell: what a future does that is handed on, as to a `spawn`, or runs beside another, as in a `select!`; whether two calls are about the same thing, whether a value or a text is right, and anything of TypeScript or Solidity.

A check has one line `find`, any number of lines `where`, which all have to hold for a place that is meant, and any number
of lines `must`. Without one it lists the places with their code, and ends with 0 where there is one and with 3 where there
is none. A name is the end of a path, `*` in it stands for any one name, and a name that the code has not is
refused. A step is `call of F`, `make of T`, `set of T.f` or `read of T.f`, the same wherever it stands. Behind `from` stands also what a function of ours is given: `arg q of F`, by its name or its
number from 1, or `each arg of F`.

Several steps with `or` between them count as one: `after call of F or call of G gave Ok` asks that each way did the one or the
other, and came through that case of it. A list gives such steps a name, which then stands wherever a step does, and behind
`in` where all of them are calls:
```text
group lasting write
call of fs::write or call of fs::rename
set of Store.tip
```
A group of what functions are given stands behind `from` alone, and `each arg of` may stand before a group of calls:
```text
group door
call of api::search or call of api::history

group outside
each arg of door or call of env::var
```
A group may hold one above it. The answer names what each group stands for. A name in the list that the code has not is told
with its group, and a no that rests on it is not known; a group of which the code has nothing is refused.

| Places | |
|---|---|
| a step | each place that does it; a function that is handed on counts as called |
| `way out of F` | each place that sets what a function answers |
| `match on E` | each place that branches by an enum of ours |
| `crash`, `crash of index` | each place at which Rust itself may end the program: an `index`, a `slice`, a `division`, an `overflow` |
| `fn F` | the function itself; of a trait's function each one that stands for it |

| Asked | Every way … |
|---|---|
| `after <step>` | … to the place has done the step: that it ran, not how it ended, nor for what |
| `after call of F gave Ok` | … came through that case of its answer: `Ok`, `Err`, `None`, `true`, `Ok(true)`, a variant |
| `then <step>` | … from the place onwards does it; one that fails early counts too |
| `in F`, `in crates/x/` | … comes through the function; the place lies in that folder |
| `changed` | behind `where` alone: the change touched the place's line or the function that holds it, by lines that it took out too |
| `in a loop` | … runs in a loop; of a way out: it leaves one |
| `arg A from <source>` | … makes the argument or the field `A`, by its name or its number from 1, of that in all its parts: a step, `const C` or `a fixed value`. A named constant counts by its name and by its value, and so does the same value written out, where the constant is of ours and one number or text |
| `each arg …` in place of `arg A …` | … each thing that the place is given, asked by itself, and of a struct each field that the called function reads; `is` asks of one argument alone |
| `arg A is T` | … gives the argument `A` of a call this type: a struct, an enum, or `str`, `u32`, `slice`, `array`, `tuple`, `pointer`, `function`, `closure`, `future` |
| `arg A compared` | … branches by the argument `A`, or the code fixes it |
| `arg A at most <limit>`, `less than`, `at least`, `more than` | … leaves `A` only what stands so to the limit: `const C`, `a fixed value`, `call of F` or `read of T.f`, of whichever value |
| `an error` | the way out is a failure |
| `result lost`, `result handed on` | the failure in the call's answer is dropped or replaced; it goes to the caller |
| `names every case`, `names every case of E` | the branch leaves none to the rest; the function names each |
| `reads every field of T` | the function reads each |

A case is followed through a `?`, a `match`, `is_ok` and their like, and into functions of ours: one that answers `Ok` only
where `F` gave its case stands for `F` by its own `Ok`.

`not` before one asks that no way does it, and `maybe` that one does. `or` stands between two in one line: steps before
a place and `in F` are joined on each way, others are read apart. `here` behind `after` or `then` leaves out whatever
runs the function. A value of which only a part is from there is a no for `not`, and is not known otherwise.

The type of an argument is told without its references and without the types that it is made for: a `&Vec<String>` is a `Vec`.
It is the one that the call gives, after Rust made a `&str` of a `&String`. Where it is a type parameter, as the `T` of
`fn save<T: Row>(row: T)`, each caller says which. Behind `dyn` only the running program knows it, and the type that
another crate's trait names, as `T::Item`, is not known either.

A value is compared where an `if`, a guard or a `match` is by it, or by a plain copy of it in a type that has room for
it. A fixed value, the limit itself, `min`, `max` and `clamp` say as much as a branch does. It is a no where a way brings
a value that nothing bounds, up to a function that nobody calls. It is not known where a part of it is compared, or
something that is worked out of it, and where it may have changed since. A function of ours that is given it and branches
by it on each way counts for `compared`; for a limit it is not known there. Nor is a limit known where the value is
calculated, as `n % 8`. What a loop over `0..n` gives is less than `n`. Two elements of one list
are not told apart: a look at `all[i]` counts for a copy of it alone, as `let one = all[i]`. That a value was compared does
not say that the limit is the right one.

With `each arg` all lines speak of the same one: `where each arg from outside` and `must each arg compared` ask of each
argument that comes from outside whether it was compared. The place is right where all of those are, and a no names the one
that is not. What a method is called on is not among them, neither at a place nor behind `from`: `arg self` names it.

What `arg q of F` names is set by others where nothing here calls `F`: then it comes from no other source, so a value as it
was given is a no for `from call of clean`. A field of it is followed on the way that the value takes. A value of the same
type elsewhere is not known to be another one, nor is any field of what most of the program is handed, as its settings. The
answer names the way: who gives the value, and each function of ours that handed it on.

A `crash` has values of its own for `arg`: `index` and `length`, `range`, `divisor` and `number`, `left` and `right`. One
that the code alone shows to fit is no place, such as a division by 2. A borrowed number that is divided or added counts
too, and a `Duration` that is divided. What `unwrap`, `expect` and `panic!` do are calls.

An answer is followed into a tuple, a struct and a variant, and into functions of ours. A borrow of it, a copy and what
`is_ok`, `==` and their like say of it have to be looked at on each way too; one on which a log line is switched off is a
way. What is put into a list that the function made, taken by a closure or given to a function that no rule is about is
not known.
