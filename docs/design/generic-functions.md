# Generic functions and constraints

## The problem

Functions cannot be generic. Generic classes lower to C++ templates, and some
operations on `T` pass `cutec` and fail inside the C++ compiler:

```cute
class Show<T> {
    var v: T
    init(v: T) { self.v = v }
    fn text() -> String { "{v}" }
}
struct Q { x: Int }
fn main() {
    let s = Show(Q(3))
    print(s.text())
}
```

`cutec check` accepts it. g++ stops in `runtime.h` with `static assertion
failed: a value of this type cannot be put into a string`. Other operations are
already refused in the class itself (`best < x` gives `` cannot compare `T` with
`T` ``, `total + x` gives `` `+` does not work on `T` and `T` ``).

## Syntax

```cute
fn first<T>(xs: [T]) -> T? { ... }
fn largest<T: Comparable>(xs: [T]) -> T? { ... }
fn index<K: Hashable, V: Printable + Equatable>(m: [K: V], v: V) -> K? { ... }
fn mapBoth<T, U>(a: T, b: T, f: fn(T) -> U) -> [U] { [f(a), f(b)] }
class Cache<K: Hashable, V> { ... }

let n = largest([3, 1, 2])            // T inferred
let e = empty<String>()               // explicit, all parameters or none
```

### Inference

1. Unify the declared parameter types with the types of the arguments that are
   not closures. `[]` and `null` say nothing. Sized integers widen to `Int`.
2. Type each closure argument with the parameter types now known, and unify its
   result.
3. If something is still unknown, unify the declared result with the expected
   type (`let x: [String] = empty()`).
4. Otherwise: `` cannot infer `T`; write `empty<...>()` with the type ``.

Two different answers for one parameter are reported as `` `T` is `Int` from
argument 1 and `String` from argument 2 ``.

### Parsing explicit type arguments

Today only names that start with a capital take `<...>`. A function name is
lower case, and `f(a < b, c > (d))` must keep meaning two comparisons. A lower
case name takes type arguments only when `<` follows it with no space and the
matching `>` is followed by `(`. Comparisons written by `cutec fmt` have spaces,
so no formatted program changes.

## Constraints

A generic function may only do with a `T` what its constraints allow. Without
constraints a value of `T` can be passed, returned, stored in variables, lists,
fields and map values.

| Constraint | Allows | Types that satisfy it |
|------------|--------|-----------------------|
| `Equatable` | `==`, `!=`, `contains` | what `Symbols::comparable` accepts today |
| `Comparable` (includes `Equatable`) | `<` `<=` `>` `>=`, `sorted()`, `min`, `max` | numbers, `String`, a type that declares it (below) |
| `Hashable` (includes `Equatable`) | `Set<T>`, map keys | what `Symbols::is_hashable` accepts today |
| `Printable` | `"{x}"` | numbers, `Bool`, `String`, types that declare `: Printable` and have `fn toString() -> String` |
| an interface name | its methods and properties | types that declare it |

There is no `Numeric` constraint. Arithmetic on `T` stays an error, as today.
`Comparable` for user types is `fn lessThan(other: Self) -> Bool` with
`: Comparable`; it is step G6 and can be left out.

The function body is checked once, with `T` unknown, so an error names the line
in the generic function and the missing constraint. A call site is checked
against the constraints, so an error names the caller's line and the type. The
C++ compiler has nothing left to reject.

```
error: `largest` needs `T: Comparable`, and `Point` is not
  4 |     let p = largest([Point(1, 2)])
error: `<` needs `T: Comparable`
  2 |         if best < x { ... }
```

### Generic classes

Existing classes have no constraints and rely on the template being
instantiated later, so they cannot be made strict without breaking programs.
Instead:

- Each operation on an unconstrained class parameter is recorded as a
  requirement of the class. `Symbols::key_params` already does this for
  hashing.
- A construction `Show(Q(3))` is checked against the recorded requirements:
  `` `Show<Q>` needs `Q` to be `Printable`, because `Show.text` puts `v` into a
  string ``.
- Requirements pass through nesting: a class that builds a `Show<T>` inherits
  them. Computed to a fixed point over the module.
- A class that writes a constraint on a parameter is strict for that parameter,
  like a function.

## Generated C++

```cute
fn largest<T: Shape>(xs: [T]) -> T? { ... }
```

```cpp
// in the .cute.h
namespace cute_fn {
template <class T> cute::nullable<T> largest(const QList<T> &xs) {
    cute::nullable<T> best{};
    for (const T &item : xs) {
        cute::local_t<T> x = item;            // Checked<X> when T is X*
        if (!best || cute::deref(x).area() > cute::deref(cute::held(best)).area()) best = item;
    }
    return best;
}
}
// every call writes the arguments, so C++ deduction never decides anything
cute_fn::largest<Panel *>(panels);
```

Additions to the runtime:

- `cute::local_t<T>`: `cute::Checked<X>` for `T = X*`, otherwise `T`. A nullable
  local uses `cute::Weak<X>` the same way.
- `cute::deref(x)`: the thing a method is called on, for a value, a pointer, a
  `shared_ptr`, a `Checked` and an interface value. It must be one trait with a
  specialisation per kind. The first prototype used overloads and both
  compilers picked the plain `T &` one: `no member named 'area' in
  'std::shared_ptr<Circle>'`.

Generic functions go in the header. Constraints are not repeated as C++20
concepts, since a second statement of the same rule could disagree with the
first.

## Ownership

- `T` is never an `owned` type. An `owned` object passed as `T` is borrowed, the
  same rule generic classes follow ("refers to objects, never owns them").
- `owned T` cannot be written in this version: `T` may not be an object. A
  factory is written with the concrete type, or as `fn() -> T` where the caller
  chooses `T` as a class.
- When `T` is an object, the template is instantiated with `X*`, and every
  parameter and local of type `T` is a checked reference. Using one after the
  object is gone stops the program with the usual message.
- A call's result depends on every object passed to it (existing rule 5 of the
  ownership section), so a generic function cannot be used to move a reference
  out of its owner's scope.
- When a parameter is a generic class that holds `T` and `T` is an object, the
  call counts as storing into that instance, as a method call does today.
- Lists and generic classes of objects still hold plain pointers. This design
  does not change that known hole.
- A stored closure that captures a `T` adds a requirement: `T` cannot be an
  object that is not a QObject. It is reported at the call.
- `async` generic functions add `T` objects to their `cute::Guard` with a helper
  that gives null for other types.

## Errors

| Cause | Message |
|-------|---------|
| missing constraint in body | `` `<` needs `T: Comparable` `` |
| type does not satisfy | `` `largest` needs `T: Comparable`, and `Point` is not `` |
| inference | `` cannot infer `T`; write `empty<...>()` with the type `` |
| unknown constraint | `` `Comparble` is not a constraint or an interface `` |
| `owned T` | `` `owned T` is not supported: `T` may not be an object `` |
| growing recursion | `` `nest` calls itself with a larger type, which would never end `` |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| Monomorphise inside `cutec` | classes already lower to templates, and C++ does the copying for free |
| Unconstrained templates, errors from C++ | the problem being solved |
| Strict checking of existing generic classes | breaks programs that compile today |
| Infer function constraints from the body | the signature would not say what a caller must provide, and an edit would break callers |
| `where` clauses, associated types, conditional conformance | no use case among callbacks, strategies and repositories |
| Turbofish `f::<Int>()` | a second spelling for what `Box<Int>()` already writes |

## Compiler changes by file

| File | Change |
|------|--------|
| `ast.rs` | `FnDecl.type_params: Vec<(Name, Vec<Name>)>`; same for `TypeDecl` |
| `parser.rs` | type parameters after a function name; `call_type_args` rule for lower case names |
| `fmt.rs` | print constraints and type arguments |
| `types.rs` | unchanged: `Ty::Param` exists |
| `symbols.rs` | resolve a signature with its parameters; constraint table; `satisfies(ty, constraint)`; class requirements to a fixed point |
| `lower.rs` | move `unify` out of `construct_class` and use it for calls; two-pass argument typing; allow operations by constraint; record requirements; `deref` and `local_t` for `T` |
| `emit.rs` | template head for functions, definitions in the header |
| `lsp.rs` | go to definition on a type parameter |
| `runtime/cute/runtime.h` | `local_t`, `deref`, guard helper |

## Depends on

- Run-time checks merged, for `Checked` and `Weak` of any object.
- Interfaces (I1) for interface constraints. Built-in constraints do not need
  it.
- The module design: a generic function or class exported from a module must
  have its body in the header, and its constraints and recorded requirements
  must be part of what an importer sees.
- The testing design for a test harness; the steps below use `main`.

## Risks

- Two rule sets for classes (inferred) and functions (declared). The messages
  are the same, which keeps the difference small.
- A template body that uses a construct that only works for one kind of `T`
  fails in C++ again. Each new operation on `Param` needs a test instantiated
  with a number, a struct, a class, an object and an interface value.
- Error messages for inferred class requirements must name the method and the
  line, or they read as arbitrary.

## What was measured

`g1.cpp` (g++ 15.2 and clang 21.1, address and undefined-behaviour sanitizers)
instantiates `largest`, `top` and `show` with a struct, a class, a QObject,
numbers, strings and an interface value. Output on both:

```
area 9
area 12
area 9
9
pear
false
area 27
area 5
cute: used a borrowed object that was already deleted
```

The last line is a generic function whose `T` parameter was deleted by a
callback before use. The prototype found the `deref` overload problem above. It
did not build the `Weak` form for nullable object locals, `async` generics or
the class requirement inference.

## Steps

### G1. Generic functions with no constraints

Depends on: nothing beyond today.

```cute
fn firstOr<T>(xs: [T], other: T) -> T { xs.first() ?? other }
fn main() {
    print("{firstOr([1, 2], 0)} {firstOr<String>([], "none")}")
}
```

Expected output: `1 none`. Fail case: `a == b` on `T` reports
`` `==` needs `T: Equatable` ``.

### G2. Built-in constraints

Depends on: G1.

```cute
fn largest<T: Comparable>(xs: [T]) -> T? {
    var best: T? = null
    for x in xs { if best == null || best! < x { best = x } }
    best
}
struct P { x: Int }
fn main() { print("{largest([3, 9, 4])!} {largest(["b", "a"])!}") }
```

Expected output: `9 b`. Fail case: `largest([P(1)])` reports the message in the
table.

### G3. Closures and inference in two passes

Depends on: G2, closures C2.

```cute
fn mapBoth<T, U>(a: T, b: T, f: fn(T) -> U) -> [U] { [f(a), f(b)] }
fn main() { print(mapBoth(1, 2, |n| "n{n}").join(",")) }
```

Expected output: `n1,n2`.

### G4. Objects as `T`

Depends on: G1, merged run-time checks.

```cute
object Item: QObject { prop name: String = "a" }
fn second<T>(x: T, y: T) -> T { y }
fn main() {
    let a = Item()
    var b: owned Item? = Item(name: "b")
    let r = second(a, b!)
    print(r.name)
    b = null
    print(r.name)
}
```

Expected: `b`, then a compile error
`` `r` refers to an object of `b`, which has been replaced or moved ``. With the
last line removed it prints `b`. A second case that deletes through a callback
prints the run-time message.

### G5. Requirements of generic classes

Depends on: G2. Test: the `Show(Q(3))` program above gives
`` `Show<Q>` needs `Q` to be `Printable` `` from `cutec check`; `Show(3)` prints
`3`; every program in `tests/run` still passes.

### G6. Declared class constraints, `Comparable` for user types (optional)

Depends on: G5, interfaces I1.

```cute
struct V: Comparable {
    n: Int
    fn lessThan(other: V) -> Bool { n < other.n }
}
fn main() { print("{largest([V(1), V(5)])!.n}") }
```

Expected output: `5`.
