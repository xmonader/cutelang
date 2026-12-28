# Milestone 2: programs with many parts

Status: approved on 2026-12-27 with the recommended decisions. A feature is implemented
only when the language reference (`SYNTAX.md`) describes it.

Goal: a program of several thousand lines can be split into modules, wired with
interfaces, and tested. The milestone ends with such a program, not with the last
feature.

The designs are in `docs/design/`. Each lists its steps with an acceptance program.
Where this file and a design differ, this file wins.

## Phases

| Phase | Content | Steps in the designs | Done when |
|-------|---------|----------------------|-----------|
| A | Lists, maps and generic classes check the objects they refer to | collections 1 to 4 | the program in collections section 1 stops with a message instead of reading freed memory |
| B | Function types and stored closures | closures C1 to C7 | a callback kept in a field runs, clears itself, and stops with a message when its object is gone |
| C | Test framework for executables | testing 1 to 7, 9 | `ctest` runs the tests of the todo example and names the failing `.cute` line |
| D | Generic functions, then interfaces | generic functions G1 to G5, interfaces I1 to I6 | the dependency injection program in the interfaces design prints its expected output, and its test uses a fake |
| E | Owned and child collections in fields | collections 5 to 12 | the flow layout owns its items; memory checks are clean |
| F | Modules | modules 1 to 12, testing 8 | an application and two libraries build; editing a function body rebuilds no importer |
| G | Proof application | below | below |

A comes first because it closes a memory hole that exists today. B is needed by D
and E. C can run beside B. F comes last among the features because it touches most
of the compiler, and doing it earlier would force every other step to be rebased.
Each phase ends with a review by somebody who did not write it, and a merge.

Left out until somebody needs them: user-defined `Comparable` (G6), `async` interface
methods (I7), generic interfaces, interface inheritance, downcasts, closures that own
objects, a package manager, and counting live instances (C8).

## Proof application

Three to five thousand lines of Cute, written only with documented features: a project
tracker with a `Models` library, a `Storage` library (JSON files and an HTTP client
behind one interface), a widgets front end, and a QML dashboard on the same models. Its
tests replace storage and network by fakes. Done when it passes the memory checker,
when each compiler defect found on the way is fixed with a regression test, and when
the build times of a clean build and of a one-line change are recorded in this file.

Done as `apps/tracker`: 3,597 lines of Cute, 1,661 lines of tests (84 tests) and 208 lines
of QML, in the modules `Models`, `Storage` and `Dashboard`, a widgets program and a server.
The tests pass with g++, clang++, shared libraries and the memory checker. Build times on
2026-12-28 with Ninja, 4 jobs, 22 cores and a load of 5 to 8:

| Change | Time | C++ files compiled |
|---|---|---|
| clean build | 94.9 s | 90 |
| nothing | 0.02 s | 0 |
| a line in a body of `Models` | 4.0 s | 1 |
| a new public function in `Models` | 80.3 s | 62 |
| a line in a widget file | 6.0 s | 2 |
| a line in a test | 6.0 s | 1 |

`cutec` alone takes 0.3 s for the program. A changed declaration in a module that everything
uses is the weak point: it recompiles two thirds of the files.

## Decisions

Decided as recommended. The designs assume these.

1. Module declarations are public unless marked `private`, as members are today.
2. Another module can override a method only when it is marked `@virtual`.
3. The compiler infers which calls may replace an owned object, across modules too, and
   names the library function in the error.
4. A function parameter may only be called; `@stored` allows keeping it.
5. A stored closure does not keep `self` alive. `let me = self` does.
6. An interface value takes over a new object, `Greeter(SqlUsers())`, and refers to a
   named one with a check at each call. It is the one place where a field may refer to
   an object it does not own.
7. A weak list element whose object is deleted becomes `null` and keeps its place.
8. Borrowed lists stay forbidden in fields.
9. `for` skips deleted elements in `[owned T]` and `[child T]` lists. In a borrowed list
   it stops with the usual message. This changes collections section 3.2, which skips
   in every list.

## Corrections to the designs

- A list of children is written `var labels: [child QLabel]`. The form
  `child var labels: [QLabel]` in one collections example is not used.
- An interface value inside a list, `[Store]`, follows the rules of a single interface
  value. It is allowed in fields.
- The registry behind the deleted-object checks must be exported from shared libraries
  (modules step 10). With hidden visibility each library had its own registry, and a
  deletion in one was not seen in another.
- Function values, generic bodies, `@stored` and constraints are part of what a module
  exports. Modules steps 5 and 8 cover them.

## Risks

- Modules make every type name aware of its module, which touches most of `lower.rs`.
  Golden files must stay unchanged for programs without modules.
- Two kinds of closures and interface values with two lifetimes add rules to learn.
  `SYNTAX.md` must show each with an example, and errors must name the fix.
- Phase A turns some undetected errors in existing programs into stops.
- A checked reference takes 48 bytes instead of 8. Iterating a million of them took 10 to
  24 ms instead of 6 to 12 ms.
