# Mlinzi design notes

This document explains why Mlinzi works the way it does. For how to use it, see the [README](../README.md).

## The one idea

**A type can carry a guard**, a range baked into the type itself:

```
int[0..120]        whole numbers from 0 to 120
float[0.0..1.0]    floats between 0 and 1
text[1..40]        text between 1 and 40 characters
int[1..]           1 or more (either end can be open)
```

The goal is that impossible values die at the border (where they enter a variable, a function or the program) instead of travelling three functions further and causing a confusing bug. Almost every other decision below supports that goal.

## Where guards are enforced

A guard is checked whenever a value **lands in** a guarded place:

| Place | Example |
|---|---|
| declaration | `set age: int[0..120] = x` |
| assignment | `age = x + 1` |
| function argument | `percent(got, total)` against `whole: int[1..]` |
| return value | `return x` in a `-> int[0..9]` function |
| input | `input age: int[0..120] <- "Age? "` |

Inside an expression, a guarded value behaves like its plain base type. `age + 1` is just an `int`, and the guard only matters when the result lands somewhere guarded again.

### Compile time versus runtime

If the compiler can work out the value, it checks the guard immediately and a violation is a **compile error**. Otherwise it generates a **runtime check** that stops the program with a message pointing at the source position.

The compiler can work out values built only from literals, using `+`, `-`, `*` (on ints and floats), unary minus, and `++` on text. So `set a: int[0..10] = 5 * 3` is a compile error, and `percent(3, 0)` doesn't compile. Anything involving a variable, a function call, `/`, `div`, `mod` or `^` is left for runtime.

`input` is special: instead of failing, it re-asks until the value fits the type.

For `text`, a guard counts **characters**, not bytes.

## Decisions and their reasons

**No implicit conversions.** `1 + 2.5` is an error. You write `float(1) + 2.5`. A guard like `int[0..9]` is only meaningful if values can't silently change type on the way in. The conversions are `int(x)` (truncates toward zero, runtime error if out of range), `float(x)`, and `str(x)`.

**`/` always gives a float, `div` gives a whole number.** `7 / 2` is `3.5` and `7 div 2` is `3`. There is no "why is 7/2 equal to 3?" trap.

**`++` joins text; `+` is only for numbers.** One symbol never means two things.

**Logic is spelled with words** (`and`, `or`, `not`) and booleans are `yes` and `no`, so code reads like a sentence.

**Chained comparisons.** `1 <= n <= 10` means what it looks like. Each operand is evaluated once, left to right, and evaluation stops at the first comparison that fails. It rhymes with guards: `int[1..10]` is the same idea at the type level.

**`fix` and `set`.** `fix` is locked and `set` is changeable, so you can tell at a glance which is which. Parameters are locked, and variables created by `input` are locked too.

**No shadowing.** A name can't be declared while an earlier one with the same name is still in scope. This prevents a whole class of "which `x` did I mean?" bugs, and it keeps the generated C simple (in C, `int x = x + 1` in a nested block refers to the new `x`). Sibling blocks can reuse names, because the first one is gone by then.

**Arrows for input and output.** `input n: int <- "prompt"` and `output <- value` look like what they do: data flowing into a variable, and out to the screen.

**Arithmetic refuses to silently go wrong.** Integer overflow, division by zero (including float division), and negative integer exponents are runtime errors with a source position, never wrapped-around garbage.

**Evaluation order is left to right, guaranteed.** C doesn't promise this for function arguments, so when more than one part of an expression contains a function call, the generated code evaluates the parts into temporaries first, in order. `and` and `or` short-circuit.

**Functions can be defined in any order.** The checker reads all signatures first. Functions can see global variables, and a function with a return type must return on every path.

**`output` accepts any type.** Joining text and numbers still needs an explicit `str()`.

## The pipeline

```
source -> lexer -> parser -> checker -> C generator -> gcc -> executable
```

1. **Lexer** (`lexer.rs`): turns text into tokens with line and column numbers. A `.` only starts a decimal if a digit follows, which is why `int[0..120]` lexes as `0`, `..`, `120`.
2. **Parser** (`parser.rs`, `ast.rs`): builds a syntax tree. One function per precedence level handles operators; `^` is right-associative and unary minus binds looser than `^`.
3. **Checker** (`checker.rs`): resolves types, validates guards (`bool[0..1]` and `int[10..5]` are rejected), checks every expression and statement, folds literal constants for compile-time guard checks, and **stamps each expression's type on the tree** so the code generator doesn't have to work it out again.
4. **C generator** (`codegen_c.rs`): walks the checked tree and writes C. It wraps values in runtime guard checks where the checker couldn't decide.
5. **Runtime** (`runtime.h`): a small C header compiled into every program: guard checks, safe arithmetic, text helpers, float formatting, and the input loops.

The compiler is the only thing that knows Mlinzi. After step 4 it hands plain C to `gcc`.

## Known limitations

- Output requires `gcc` (or a compatible compiler): the generated C uses GNU statement expressions and overflow builtins.
- Text is never freed. Programs are expected to be short-lived.
- `mod` follows C: the result takes the sign of the left operand, so `-7 mod 3` is `-1`.
- Ints are 64-bit and floats are IEEE doubles.
- `input` reads lines up to 1023 characters.
- There are no arrays, no random numbers, no files, and no `char` type yet (the lexer has a `Char` token waiting for it).
- Compile errors stop at the first problem rather than listing all of them.

## Roadmap

- A `char` type.
- A native backend that emits assembly directly (`--emit asm`), kept alongside the C one. The C backend then doubles as a reference: when the two disagree on a program, one of them has a bug.
- Arrays and `for` loops.
- Reporting several errors at once.
