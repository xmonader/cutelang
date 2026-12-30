---
title: Strings
summary: String literals, escapes, interpolation, multi-line and raw strings, and String methods.
---

## Literals

| Form | Escapes | `{expr}` | Over several lines |
|------|---------|----------|--------------------|
| `"..."` | yes | yes | no |
| `"""..."""` | yes | yes | yes |
| `r"..."` | no | no | no |
| `r"""..."""` | no | no | yes |

A `String` is a Qt `QString`. `length()` counts UTF-16 units, so a letter is one
and an emoji is two.

## Escapes

| Escape | Character |
|--------|-----------|
| `\n` `\t` `\r` `\0` | newline, tab, carriage return, NUL |
| `\\` `\"` | backslash, quote |
| `\{` `\}` | braces |
| `\u{1F600}` | the Unicode scalar with that hexadecimal number |

Any other escape is an error.

```cute error
fn main() {
    print("a\qb")
}
```

```text
main.cute:2:13: error: unknown escape `\q`
  2 |     print("a\qb")
    |             ^^
```

```cute
fn main() {
    print("a\tb \u{48}\u{69} \{x\}")
}
```

```output
a	b Hi {x}
```

## Interpolation

`{expr}` inside `"..."` and `"""..."""` puts the value of `expr` into the text.
The expression may contain string literals. The type must be a number, `Bool`,
`String` or a type parameter with `Printable`. Lists, structs, enums and Qt
values are refused: build the text from their parts.

```cute
fn main() {
    let price = ["tea": 3]
    print("tea costs {price["tea"] ?? 0}, two cost {2 * (price["tea"] ?? 0)}")
    print("{true} {1.5}")
}
```

```output
tea costs 3, two cost 6
true 1.5
```

```cute error
fn main() {
    print("{[1, 2]}")
}
```

```text
main.cute:2:13: error: cannot put a `[Int]` into a string
  2 |     print("{[1, 2]}")
    |             ^^^^^^
```

A `{` that starts no expression is an error. Write `\{` for a brace.

```cute error
fn main() {
    print("{ \"x\": 1 }")
}
```

```text
main.cute:2:14: error: `{` in a string starts an interpolation; write `\{` (and `\}`) for a brace
  2 |     print("{ \"x\": 1 }")
    |              ^
```

## Strings over several lines

`"""` may contain quotes. When the opening quotes end their line, the string
starts on the next line and ends before the line break in front of the closing
quotes, which stand on their own line. The indentation of that last line is
removed from every line. A line indented less is an error, and blank lines are
fine.

```cute
fn main() {
    let poem = """
        roses
          are "red"
        """
    print(poem)
}
```

```output
roses
  are "red"
```

```cute error
fn main() {
    let s = """
        one
      two
        """
}
```

```text
main.cute:4:1: error: this line is indented less than the closing `"""`
  4 |       two
    | ^^^^^^^^^
```

## Raw strings

A raw string has no escapes and no interpolation, for regular expressions, JSON
and paths. `r"..."` ends at the next quote.

```cute
fn main() {
    let digits = r"(\d+)-(\d+)"
    let sample = r"""
        {"name": "a", "tags": []}
        """
    print(digits)
    print(sample)
}
```

```output
(\d+)-(\d+)
{"name": "a", "tags": []}
```

## Empty and null text

A text that the program writes is empty, never Qt's null string, which Qt SQL
stores as `NULL`: `""`, `String()`, a `String` field or `prop` without a
default, and an interpolation whose parts are all empty. A text that Qt returns
can still be null, and `isNull()` tells.

## Methods

The methods of `QString` are available, among them `trimmed`, `split`,
`startsWith`, `endsWith`, `contains`, `toUpper`, `toLower`, `repeated`,
`rightJustified`, `leftJustified`, `toInt`, `toFloat`, `length`, `isEmpty` and
`replace`. `s[i]` is the `i`th UTF-16 unit as a `String`, and stops the program
outside the string. A `[String]` also has the `QStringList` methods, such as
`join`.

`replace` changes the string it is called on and returns nothing, so it needs a
`var`.

```cute
fn main() {
    var path = "a\\b"
    path.replace("\\", "/")
    print(path)
    print("-".repeated(5))
    print("{7}".rightJustified(2, QChar(48, 0)))
    print(String.number(255, 16))
    print(["a", "b"].join("+"))
    print("abc"[1])
}
```

```output
a/b
-----
07
ff
a+b
b
```

```cute error
fn main() {
    var path = "a\\b"
    let fixed = path.replace("\\", "/")
}
```

```text
main.cute:3:17: error: this expression has no value
  3 |     let fixed = path.replace("\\", "/")
    |                 ^^^^^^^^^^^^^^^^^^^^^^^
```
