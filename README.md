# Mlinzi

> A small programming language where types carry their own bouncer.

Mlinzi (Swahili for "guard") is a statically typed language and compiler, written in Rust. Its signature idea is the **guarded type**: any type can carry a range, and the compiler enforces it twice, at compile time when the value is already known, and at runtime when it isn't. Bugs die at the border, not three functions later.

```
set age: int[0..120] = 500    // compile error: 500 doesn't fit int[0..120]
```

## A taste

```
fix pi = 3.14159

fun percent(part: int[0..], whole: int[1..]) -> float[0.0..100.0] {
    return float(part) / float(whole) * 100.0
}

main {
    input got: int[0..] <- "Questions right? "
    input total: int[1..] <- "Out of? "
    output <- "Score: " ++ str(percent(got, total)) ++ "%"
}
```

- `whole: int[1..]` means division by zero is impossible by construction. `percent(3, 0)` doesn't compile.
- `input got: int[0..]` re-asks until the user types something that fits. Bad input is rejected by the type itself.
- The `-> float[0.0..100.0]` return guard is checked before the value leaves the function.

## Build and run

You need [Rust](https://rustup.rs) and `gcc`.

```
cargo build --release
./target/release/mlinzi examples/percent.mlz     # compiles to ./examples/percent
./examples/percent
```

Options:

| Command | What it does |
|---|---|
| `mlinzi file.mlz` | compile to a native executable next to the source |
| `mlinzi file.mlz -o name` | choose the output name |
| `mlinzi file.mlz --emit c` | write the generated C instead |

## The language

**Types:** `int` (64-bit), `float`, `bool` (`yes` / `no`), `text`.

**Guards:** a range in brackets, with either end optional.

| Guard | Meaning |
|---|---|
| `int[0..120]` | whole numbers from 0 to 120 |
| `int[1..]` | 1 or more |
| `float[0.0..1.0]` | a float between 0 and 1 |
| `text[1..40]` | between 1 and 40 characters |

**Variables:** `fix` is locked, `set` is changeable. Types are inferred if you leave them out.

```
fix limit = 10
set score: int[0..100] = 0
score = score + 5
```

**Operators**, loosest to tightest: `or`, `and`, `not`, comparisons, `+ - ++`, `* / div mod`, unary `-`, `^`.

- `/` always gives a float. `div` is whole-number division, `mod` the remainder.
- `++` joins text.
- Comparisons chain: `if 1 <= n <= 10 { ... }`
- There are no implicit conversions. Use `int()`, `float()` and `str()`.

**Input and output** use arrows:

```
input name: text[1..20] <- "Your name? "
output <- "Hello, " ++ name
```

**Control flow:** `if` / `else if` / `else` and `while`.

**Functions:** `fun`, `return`, recursion, and any order of definition. Parameters are locked. Guards on parameters and return types are enforced at the call boundary.

**Other rules:** a name can't be reused while an earlier one is still in scope (no shadowing). Comments start with `//`. Every program needs a `main { }` block.

## Errors

Mlinzi tells you where the problem is.

Compile time:

```
examples/bad_arg.mlz: line 6, col 30: 0 doesn't fit int[1..], parameter 2 of 'percent'
```

Runtime, for values that couldn't be known in advance:

```
runtime error at line 3, col 7: 500 doesn't fit int[0..120], the type of 'age'
```

Integer overflow, division by zero and negative integer exponents are runtime errors too, never silent garbage.

## How it works

```
source.mlz -> lexer -> parser -> checker -> C generator -> gcc -> executable
```

| File | Job |
|---|---|
| `src/lexer.rs` | text to tokens |
| `src/parser.rs`, `src/ast.rs` | tokens to a syntax tree |
| `src/checker.rs` | types, scopes, compile-time guard checks |
| `src/codegen_c.rs` | the tree to C |
| `src/runtime.h` | the C runtime every program includes: guards, safe arithmetic, text, input |
| `src/main.rs` | the command-line driver |

## Examples

The `examples/` folder has runnable programs:

| Program | Shows |
|---|---|
| `factorial.mlz` | recursion, and a guard that makes overflow impossible |
| `fizzbuzz.mlz` | loops, `mod`, `else if` chains |
| `temperature.mlz` | floats and an open-ended guard with a negative bound |
| `greet.mlz` | text guards and functions that return text |
| `guess.mlz` | globals, `bool`, and a loop that runs until it's satisfied |
| `percent.mlz` | guards on parameters and return types |

`examples/errors/` holds programs that are **supposed to be rejected**, so you can see the compiler's messages:

```
./target/release/mlinzi examples/errors/bad_guard.mlz
```

For the reasoning behind the language, read [docs/DESIGN.md](docs/DESIGN.md).

## Tests

```
cargo test
```

The suite covers every stage, and it includes end-to-end tests that compile real Mlinzi programs with `gcc` and check what they print.

## Status and roadmap

The core language is complete. Planned next: a `char` type, a native assembly backend (`--emit asm`) alongside the C one, and more language features.
