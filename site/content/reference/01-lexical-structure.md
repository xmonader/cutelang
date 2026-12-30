---
title: Lexical structure
summary: Source text, line ends, comments, names, reserved words, literals and punctuation.
---

## Source text

A source file has the extension `.cute` and is read as UTF-8. A byte order mark
at the start is skipped. Outside strings and comments, only ASCII characters
are accepted.

```cute error
fn main() {
    let π = 3
}
```

```text
main.cute:2:9: error: unexpected character `π`
  2 |     let π = 3
    |         ^
```

The compiler reports one lexical or syntax error per file and stops there.

## Comments

`//` runs to the end of the line. `/* ... */` may span lines and nests. A block
comment that is never closed is an error.

```cute
// a line comment
/* a block comment /* with another one inside */ still a comment */
fn main() {
    print("ok")   // after code
}
```

```output
ok
```

## Where a statement ends

A statement ends at the end of its line or at `;`. Newlines inside `( )` and
`[ ]` are ignored. A line continues onto the next one in these cases:

- it ends with one of `+ - * / % = += -= *= /= == != < <= > >= && || ?? | & .. ..= => -> , ( [ { : . ?.`
  (for `>`, only when a space precedes it, so that the `>` of `Set<Int>` ends
  the line);
- the next line starts with `.`, `?.`, `&&` or `??`;
- the next line starts with `||` and is indented further than the line on which
  the expression began. `||` also starts a closure without parameters.

```cute
fn main() {
    let sum = 1 +
        2
    let doubled = [1, 2, 3]
        .map(|x| x * 2)
    let both = sum > 2
        && doubled.size() == 3
    let a = 1; let b = 2
    print("{sum} {both} {a + b}")
}
```

```output
3 true 3
```

A leading `-` or `+` does not continue the line before: `let d = 1` followed by
a line `-a` is two statements.

## Names

A name is `[A-Za-z_][A-Za-z0-9_]*`. `_` alone is the wildcard pattern. These
names are refused:

- a name that starts with `cute_`, which the generated C++ uses;
- a type name that starts with `Q` and another capital (or `Qt`), which is Qt's
  style;
- a type named `Int`, `Int32`, `Float`, `Float32`, `Bool`, `String`, `Unit`,
  `Set`, `Result` or `List`;
- a `prop` named after a C++ keyword, such as `delete`.

```cute error
struct QPoint3 {
    x: Int
}
```

```text
main.cute:1:8: error: `QPoint3`: names starting with `Q` belong to Qt
  1 | struct QPoint3 {
    |        ^^^^^^^
```

## Reserved words

These words cannot name anything:

| | | | |
|---|---|---|---|
| `async` | `await` | `break` | `class` |
| `continue` | `else` | `enum` | `extern` |
| `false` | `fn` | `for` | `if` |
| `import` | `in` | `let` | `match` |
| `null` | `object` | `return` | `self` |
| `struct` | `super` | `true` | `var` |
| `while` | | | |

After a `.`, any word is a member name, so a Qt method called `match` can be
called.

## Words with a meaning in one place

These are ordinary names everywhere except where the construct they belong to
can stand:

| Word | Meaning where it applies |
|------|--------------------------|
| `interface` | at the start of a declaration |
| `prop`, `signal`, `on`, `tree`, `init`, `deinit` | members of a type |
| `private`, `override`, `slot` | before a declaration or member |
| `owned`, `child`, `weak` | before a type or a field |
| `as` | `as?`, and `as name` in a `tree` |
| `background` | before a call on the same line |
| `test`, `setup`, `cleanup`, `assert`, `stops` | in test files |

```cute
struct Words {
    prop: Int = 1
    signal: Int = 2
    weak: Int = 3
}

fn main() {
    let w = Words()
    let on = w.prop + w.signal + w.weak
    let test = on * 2
    print("{test}")
}
```

```output
12
```

## Number literals

| Form | Type | Notes |
|------|------|-------|
| `42`, `1_000_000` | `Int` | `_` may appear between and after digits |
| `0x2A`, `0xFF_FF` | `Int` | there are no binary or octal forms |
| `1.5`, `2.5e3`, `1e3`, `1e-7` | `Float` | a point needs a digit on both sides |

An integer literal must fit in a signed 64-bit number. `9223372036854775808`
is accepted only after a minus sign. A literal that is too large, or has a
letter after it, is an error.

```cute
fn main() {
    print("{0x2A} {1_000} {1e3} {-9223372036854775808}")
}
```

```output
42 1000 1000 -9223372036854775808
```

```cute error
fn main() {
    let mask = 0b1010
}
```

```text
main.cute:2:16: error: invalid number
  2 |     let mask = 0b1010
    |                ^
```

There are no character literals. See [Strings](../reference/05-strings.md) for
string literals.

```cute error
fn main() {
    let c = 'a'
}
```

```text
main.cute:2:13: error: Cute has no character literals: write a string, `"a"`, or `QChar(97, 0)` for a `QChar`
  2 |     let c = 'a'
    |             ^
```

## Punctuation

The lexer knows these tokens, and takes the longest one that fits:

```text
..=  =>  ?.  ??  &&  ||  ==  !=  <=  >=  +=  -=  *=  /=  ..  ->
+  -  *  /  %  =  <  >  !  .  ,  :  ;  (  )  [  ]  {  }  |  &  ?  @
```

There is no `%=`, `++`, `--`, `<<`, `>>`, `^` or `~`.
