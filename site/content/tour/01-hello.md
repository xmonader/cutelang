---
title: Hello, world
summary: A program is a fn main that calls print.
---

A Cute program starts in `fn main`. A function is declared with `fn`, and
`print` writes one line to the terminal.

```cute
fn main() {
    print("Hello from Cute")
}
```

```output
Hello from Cute
```

To build it you need a `CMakeLists.txt` next to `main.cute`. The
[install page](../install.md#a-first-project) shows a complete one. For programs
without windows, `Qt6::Core` is the only Qt module to link.

## Exercise

Print a second line after the first one.

```cute
fn main() {
    print("Hello from Cute")
    print("Second line")
}
```

```output
Hello from Cute
Second line
```
