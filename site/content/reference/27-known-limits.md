---
title: Known limits
summary: What the alpha does not do, what it does not check, and where it behaves unexpectedly.
---

Cute is an alpha. It runs on Linux only so far, tested with Qt 6.10.2, GCC 15
and Clang 21. The language may change, and it is not for production use.

## Missing from the language

- No function or method overloading.
- No static methods, and no methods on an `enum`.
- No inheritance between classes or structs, and no generic structs, enums,
  methods or objects.
- No guards, alternatives or ranges in patterns.
- No character literals, no tuples, no `?:` operator, no `++`, no `%=`, and no
  bit operators on `Int`.
- No exceptions.
- No way to call your own C++ (see [Qt and C++](../reference/24-qt-and-cpp.md)).
- A library without a module name cannot be tested.

## What compiles and should not be trusted

A literal that does not fit a sized integer is cut without a message.

```cute
fn main() {
    let b: UInt8 = 300
    let c: Int8 = 200
    print("{b} {c}")
}
```

```output
44 -56
```

A `match` arm that repeats an earlier one is accepted, and the first runs.

```cute
fn main() {
    match 5 {
        5 => print("first")
        5 => print("second")
        _ => print("other")
    }
}
```

```output
first
```

## What is not checked for objects

- An item that Qt creates and then deletes by itself, or that C++ deletes with
  `delete`, is not noticed.
- An item that Cute got from an override, or from a signal connected in C++ or
  QML, is not checked unless a method lent it earlier.
- An item taken out of its holder is not checked until it is lent again.
- A list given to Qt is copied as plain pointers, so an object that Qt deletes
  during the call is not noticed.
- Nothing checks what a Qt thread touches, in code marked `@unchecked`.
- A widget added to a layout that no widget ever gets has no owner and leaks.
- The two items that `QFormLayout.takeRow` returns in a struct leak their
  wrappers.

## Leaks

Class instances that hold each other through a list, a method that stores its
parameter, several functions or a field that is not a closure leak, as with any
reference counting. A `--checked` build names what is left. An object that an
interface value took over and that holds that value again leaks.

## Async and background

- A signal emitted before `await` starts is missed.
- A function whose object is deleted while it awaits another `async` function
  keeps its frame until that one ends.
- A background job cannot use an unmarked part of Qt, including `QDirIterator`.
- Jobs get two seconds to stop when the program ends.

## Size

Expressions and blocks may nest 200 deep, and a chain may have 2000 links.
