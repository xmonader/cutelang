---
title: Interfaces
summary: interface declarations, conformance, defaults, interface values, constraints and signals.
---

## Declaration

```text
interface Name {
    fn method(a: T) -> R
    async fn fetch(p: String) -> String
    fn summary() -> String { default body }
    prop name: String
    signal changed(a: T)
}
```

An interface has methods, `prop` requirements and signals. It has no fields,
takes no type parameters, extends nothing and cannot be `extern`. `interface`
is a word only where a declaration can start.

```cute error
interface Store {
    var items: [String] = []
}
```

```text
main.cute:2:5: error: expected `fn`, `prop` or `signal`, found `var`
  2 |     var items: [String] = []
    |     ^^^
```

## Conformance

Conformance is declared after `:`, never guessed. A `class` or `struct` lists
interfaces only. An `object` names its base first, which is required, then any
number of interfaces.

Every member without a body must be present with the same parameter types and
result. A method with a body is a default: a type that does not write it gets
it, and a type that writes it replaces it without `override`. A `prop`
requirement is met by a property or a field of that name and type, and is
read-only through the interface. A private member does not count.

```cute
interface Store {
    fn add(item: String)
    fn count() -> Int
    fn summary() -> String { "{count()} items" }
    prop name: String
}

class MemoryStore: Store {
    var name: String = "memory"
    var items: [String] = []
    fn add(item: String) { items.append(item) }
    fn count() -> Int { items.size() }
}

class LoudStore: Store {
    var name: String = "loud"
    var items: [String] = []
    fn add(item: String) { items.append(item.toUpper()) }
    fn count() -> Int { items.size() }
    fn summary() -> String { "LOUD {count()} items" }
}

fn fill<T: Store>(s: T, names: [String]) {
    for n in names { s.add(n) }
}

fn main() {
    let a = MemoryStore()
    let b = LoudStore()
    fill(a, ["milk", "eggs"])
    fill(b, ["tea"])
    let stores: [Store] = [a, b]
    for s in stores {
        print("{s.name}: {s.summary()}")
    }
}
```

```output
memory: 2 items
loud: LOUD 1 items
```

```cute error
interface Store {
    fn count() -> Int
    prop name: String
}

class N: Store {
    fn count() -> Int { 1 }
}
```

```text
main.cute:6:7: error: `N` does not have `name: String`, which `Store` requires
  6 | class N: Store {
    |       ^
```

A default method can use only the members of its interface; it cannot pass
`self` on or use it in a stored closure. A method of a `struct` that changes
`self` cannot meet a requirement.

## Using an interface

As a **constraint**, `fn run<T: Store>(s: T)` works for every conforming type,
structs included, and calls are resolved at compile time. `T: Store + Printable`
asks for both.

As a **type**, `Store` and `Store?` can be kept in variables, fields, lists and
maps, passed and returned. A `class` instance or an `object` can be put in; a
`struct` cannot.

```cute error
interface Store {
    fn a()
}

struct T: Store {
    fn a() {}
}

fn main() {
    let s: Store = T()
}
```

```text
main.cute:10:20: error: a `struct` cannot be used as a `Store`; use `<T: Store>` or a `class`
  10 |     let s: Store = T()
     |                    ^^^
```

## Who owns an interface value

| Put in | The value | Lifetime |
|--------|-----------|----------|
| a `class` instance | shares it | the instance lives as long as the value |
| a new object with no owner | takes it over | deleted with the last copy, unless it got a parent |
| a named object, a field, a borrowed reference or `self` | borrows it | its owner deletes it; then a call stops and `Store?` reads `null` |

```cute
interface Named {
    fn name() -> String
}

object O: QObject, Named {
    fn name() -> String { "obj" }
}

object H: QObject {
    owned var item: O? = null
    var held: Named? = null

    fn take() {
        item = O()
        held = item!
    }

    fn drop() { item = null }
}

fn main() {
    let h = H()
    h.take()
    h.drop()
    print("{h.held == null}")
    print(h.held!.name())
}
```

```output
true
```

```text
cute: main.cute:26: `h.held` is null
```

## `async` methods

`async fn` in an interface is called with `await`. A type meets it with an
`async fn`, or with a plain `fn` whose result is there at once. A plain
requirement cannot be met by an `async fn`. `await client?.get(p)` gives `null`
and waits for nothing when there is no client. A `struct` can write only a plain
`fn`.

```cute
interface Client {
    async fn get(path: String) -> String
}

class Fake: Client {
    fn get(path: String) -> String { "fake " + path }
}

class Slow: Client {
    async fn get(path: String) -> String {
        await sleep(1)
        "slow " + path
    }
}

async fn show(c: Client) {
    print(await c.get("x"))
}

async fn main() {
    await show(Fake())
    await show(Slow())
    let none: Client? = null
    print(await none?.get("y") ?? "none")
}
```

```output
fake x
slow x
none
```

## Signals

Only an `object` can conform to an interface with a `signal`. `on value.sig`,
`.connect` and `await value.sig` work through the value. Only the object emits.

```cute
interface Feed {
    signal updated(n: Int)
    fn poke()
}

object Counter: QObject, Feed {
    signal updated(n: Int)
    fn poke() { updated(1) }
}

fn main() {
    let c = Counter()
    let v: Feed = c
    on v.updated(n) { print("got {n}") }
    v.poke()
    print("{v == c}")
}
```

```output
got 1
true
```

```cute error
interface Feed {
    signal updated()
}

struct G: Feed {}
```

```text
main.cute:5:8: error: `Feed` has signals, so only an `object` can conform to it
  5 | struct G: Feed {}
    |        ^
```

## Limits

- `==` compares identity, also between an interface value and an object. Values
  have no hash, no order and no downcast, and `weak Store?` cannot be written.
- A widget binding cannot read an interface property, which has no notify signal.
- An interface type cannot appear in a property, signal or `@invokable` that QML
  sees. QML uses a conforming object by its own members.
- An object that derives from a Qt class cannot have a required member with the
  name of one of that class, unless the Qt member is a virtual with the same
  signature.
- Class instances can form a cycle through interface fields, which leaks.
