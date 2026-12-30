---
title: Reference
summary: The exact rules of the Cute language, one topic per page, with compiled examples.
---

Each page states the syntax of one part of the language, the types involved,
what is checked at compile time, what stops the program at run time and the
limits. It is for someone who knows Cute and wants a rule; the tour teaches the
language from the start.

Every example that is a whole program was accepted by `cutec check`, every
refused one was refused with the message shown, and every output shown was
printed by the program. Where a message names a file, it is `main.cute`.

Cute is an alpha, and the language may change.

## Basics

- [Lexical structure](../reference/01-lexical-structure.md): source text, line ends, reserved words, literals
- [Grammar](../reference/02-grammar.md): the syntax in EBNF
- [Operators](../reference/03-operators.md): precedence and operand types
- [Types and literals](../reference/04-types-and-literals.md): built-in types and conversions
- [Strings](../reference/05-strings.md): literals, interpolation and methods
- [Variables and constants](../reference/06-variables-and-constants.md)

## Statements and functions

- [Control flow](../reference/07-control-flow.md)
- [Enums and match](../reference/08-enums-and-match.md)
- [Functions](../reference/09-functions.md)
- [Function values and closures](../reference/10-function-values.md)

## Types of your own

- [Structs and classes](../reference/11-structs-and-classes.md)
- [Objects, properties and signals](../reference/12-objects-and-signals.md)
- [Trees and bindings](../reference/13-trees-and-bindings.md)
- [Generics](../reference/17-generics.md)
- [Interfaces](../reference/18-interfaces.md)

## Safety

- [Ownership](../reference/14-ownership.md)
- [Null safety](../reference/15-null-safety.md)
- [Collections](../reference/16-collections.md)
- [Errors and results](../reference/19-errors.md)
- [Run-time checks](../reference/26-run-time-checks.md)

## Programs

- [Async and background work](../reference/20-async-and-background.md)
- [Modules, imports and visibility](../reference/21-modules.md)
- [QML](../reference/22-qml.md)
- [Testing](../reference/23-testing.md)
- [Qt classes and C++](../reference/24-qt-and-cpp.md)
- [cutec and CMake](../reference/25-command-line-and-cmake.md)
- [Known limits](../reference/27-known-limits.md)
