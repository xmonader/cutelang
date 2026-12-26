# Interfaces

## The problem

Only `object` types have a base, and that base is a Qt class. There is no way to
say "anything that can load a user", so a service names a concrete repository
and a test cannot replace it.

## Syntax

```cute
interface Store {
    fn add(item: String)
    fn count() -> Int
    fn summary() -> String { "{count()} items" }     // default method
    prop name: String                                // read-only requirement
}

interface Feed {
    signal updated(n: Int)                           // only objects can conform
    fn poke()
}

class MemoryStore: Store {
    var name: String = "memory"                      // a field meets a prop
    private var items: [String] = []
    fn add(item: String) { items.append(item) }
    fn count() -> Int { items.size() }
}

object SqlStore: QObject, Store, Feed {
    prop name: String = "sql"
    signal updated(n: Int)
    ...
}

struct Fixed: Store2 { ... }                         // usable as a constraint only
```

For an `object` the Qt base comes first and is required. For a `class` or
`struct` every name after `:` is an interface.

Conformance is declared, never guessed. Every member without a default must be
present with the same parameter types, result, `async` and `@stored`. A default
may be replaced by writing the method; no `override` keyword.

## Which types, and how they are used

| | `object` | `class` | `struct` |
|-|----------|---------|----------|
| may conform | yes (QObject-derived) | yes | yes |
| value of the interface type | yes | yes | no |
| `<T: Store>` | yes | yes | yes |
| interface with a `signal` | yes | no | no |

A struct is not an interface value because that would need a hidden copy in a
box, and writes to the box would not reach the original. A strategy that needs
state can be a `class`; one that does not can be a function value.

Two ways of calling:

- `fn run(s: Store)` uses a value of interface type. Calls are virtual. One
  function, and the implementation can change at run time.
- `fn run<T: Store>(s: T)` is resolved when compiled. No virtual call, and
  structs work.

## Values and ownership

`Store` and `Store?` are value types that can be kept in locals, fields, lists
and maps, passed and returned. What holding one means depends on what was put
in:

| Put in | The value | Object gone or instance alive |
|--------|-----------|-------------------------------|
| `class` instance | shares it | kept alive as long as the value |
| a new object with no owner, `Service(SqlStore())` | takes it over | deleted with the last copy, unless it got a Qt parent meanwhile |
| a named object (`owned` variable, field, borrowed reference, `self`) | borrows it, checked | a call after deletion stops with a message; a `Store?` reads null |

Compared with the two existing kinds: a `Store` holding a class behaves like the
class. A `Store` holding a named object behaves like a `cute::Checked`
reference, except that it may be kept in a field, since every use is checked.
A named owner keeps ownership, so `db` is deleted where it would be without the
interface. Replacing or clearing that owner is not a compile error for an
interface value that borrowed from it; the next call through the value is caught
at run time.

Only a temporary is taken over, because nothing else could own it. The checker's
existing errors still apply where failure is certain:

```cute
fn make() -> Service {
    let db = SqlStore()
    Service(db)      // error: returns a borrowed reference to `db`
}                    // write Service(SqlStore())
```

`==` compares identity. Interface values have no hash and no order. There is no
downcast in this version. `weak Store?` cannot be written; use `Store?` with a
named owner.

Class instances can form cycles through interface fields, as through class
fields.

## Signals and properties

An interface with a `signal` can only be adopted by an `object`, because moc
generates signals only for QObjects. `on` and `.connect` work through the
interface value:

```cute
on feed.updated(n) { print("{n}") }              // context: self, else the sender
on feed.updated(n) in panel { ... }
```

The connection ends when the sender or the context is destroyed, as any Cute
connection. Only the implementer emits. `await feed.updated` is not in this
version.

A `prop` requirement is read-only through the interface and has no notify
signal there, so a binding cannot depend on it: `` a binding cannot read
`Store.name`: an interface property has no notify signal ``. An interface that
must be watched declares a `signal`.

## Generated C++

```cpp
struct Store {
    virtual ~Store() = default;
    virtual void add(const QString &item) = 0;
    virtual qint64 count() = 0;
    virtual QString summary() = 0;
    virtual QString cute_get_name() = 0;
};
template <class Self> QString Store_summary(Self &self) { return QStringLiteral("%1 items").arg(self.count()); }

struct Feed {
    virtual ~Feed() = default;
    virtual void poke() = 0;
    virtual QObject *cute_object() = 0;
    virtual QMetaObject::Connection cute_on_updated(const QObject *context, std::function<void(qint64)> f) = 0;
};

class MemoryStore : public Store, public std::enable_shared_from_this<MemoryStore> {
    QString summary() override { return Store_summary(*this); }
    ...
};

class SqlStore : public QObject, public Store, public Feed {
    Q_OBJECT
    QString summary() override { return Store_summary(*this); }
    QObject *cute_object() override { return this; }
    QMetaObject::Connection cute_on_updated(const QObject *context, std::function<void(qint64)> f) override {
        return connect(this, &SqlStore::updated, context, std::move(f));
    }
Q_SIGNALS:
    void updated(qint64 n);
};

struct Fixed {          // no base class, so it stays an aggregate
    qint64 n;
    QString summary() const;   // calls the same template
};
```

A default method is written once as a template over the conforming type, and
each conformer gets a member that calls it. It may use only the interface's own
members. Interface methods are not `const` in C++, so `mark_const_methods` must
leave conforming methods of objects and classes non-const. A struct method that
changes `self` cannot meet a requirement.

The value type:

```cpp
template <class I> class Any {     // one runtime type for every interface
    I *p_;                          // the conforming object
    std::shared_ptr<void> keep_;    // class instance, or cute::Owned<T> of a taken-over object
    cute::Watch watch_;             // notices a deleted borrowed object
public:
    I *operator->() const;          // stops with a message when gone
    explicit operator bool() const; // false when null or gone
};
```

A field `var store: Store` is `cute::Any<Store> store`. It is null until `init`
sets it, under the existing rule for fields with no zero value.

## Qt's limits

- An interface is a plain C++ class with no `Q_OBJECT`. A QObject has one
  QObject base, listed first, and any number of interfaces after it. moc accepts
  this.
- An interface cannot derive from a Qt class, declare `tree`, or hold fields.
- A QObject cannot be a template. A generic QObject therefore stays rejected,
  including one made to implement an interface.
- A generic interface (`Repo<T>`) is not in this version. moc does accept a
  QObject whose second base is a template instance (measured), so it can be
  added without a new mechanism.
- Extern Qt types cannot be declared to conform.
- QML cannot use an interface type in a property, signal or `@invokable`
  signature. A conforming method may itself be `@invokable`.
- A requirement whose name is also a member of the object's Qt base is an error,
  except when the base method is virtual and has the same signature.

## Dependency injection with a fake

```cute
interface Users {
    fn find(id: Int) -> String?
}

class Greeter {
    var users: Users
    init(users: Users) { self.users = users }
    fn greet(id: Int) -> String {
        if let name = users.find(id) { "hello {name}" } else { "who?" }
    }
}

object SqlUsers: QObject, Users { ... }          // the real one

class FakeUsers: Users {
    var asked: [Int] = []
    fn find(id: Int) -> String? {
        asked.append(id)
        if id == 1 { "ada" } else { null }
    }
}

fn main() {
    let fake = FakeUsers()
    let g = Greeter(fake)
    print("{g.greet(1)}, {g.greet(2)}, asked {fake.asked.size()}")
}
```

Output: `hello ada, who?, asked 2`. Production code writes
`Greeter(SqlUsers())`, and the greeter owns the database object. The test keeps
its own reference to the fake and reads what was asked.

## Errors

| Cause | Message |
|-------|---------|
| member missing | `` `MemoryStore` does not have `count() -> Int`, which `Store` requires `` |
| wrong signature | `` `add` of `MemoryStore` takes `Int`, but `Store.add` takes `String` `` |
| signal interface on a class | `` `Feed` has signals, so only an `object` can conform to it `` |
| struct as value | `` a `struct` cannot be used as a `Store`; use `<T: Store>` or a `class` `` |
| not conforming | `` expected `Store`, found `Logger` `` |
| two interfaces disagree | `` `Store.name` and `Titled.name` have different types `` |
| clash with Qt | `` `Panel.update` is also a method of `QWidget` `` |
| no base | `` an `object` needs a Qt base first: `object X: QObject, Store` `` |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| Structural typing | a C++ base class must be written on the type, and accidental matches hide mistakes |
| Conformance added from outside (`extend X: I`) | a C++ class cannot gain a base afterwards |
| Two interface kinds, object and class | DI needs one field type for a real object and a fake class |
| Only classes may be interface values | a repository built on Qt classes is naturally an object |
| Interface value never owns | `Greeter(SqlUsers())` would not compile, and every service would need a second field for the owner |
| Interface value always owns a named object | passing `db` to a function would move its lifetime out of sight |
| `std::shared_ptr<I>` for objects | would delete an object that has a parent, or never notice deletion |
| Struct values boxed | a copy the source does not show |
| Interface inheritance, generic interfaces, downcasts | no need among the four use cases; all can be added later |

## Compiler changes by file

| File | Change |
|------|--------|
| `lexer.rs` | `interface` is a keyword only where a declaration can start, so existing names keep working |
| `ast.rs`, `parser.rs` | `TypeKind::Interface`; a base list; method without a body; lift "only an `object` can have a base type" |
| `fmt.rs` | print them |
| `types.rs` | `Ty::Interface(String)`; `borrows()` true, `holds_object()` false, identity `==` |
| `symbols.rs` | declare; check conformance; `ancestors` and `upcast_distance` over interfaces; const marking; Qt name clashes; QML refusal |
| `lower.rs` | `coerce` into an interface value (share, take over, borrow); calls and properties through it; `on` and `connect` through `cute_on_*`; cost of the conversion in overload choice |
| `borrow.rs` | an interface value may not leave the scope of an owner it borrowed from; replacing the owner is left to the run-time check |
| `emit.rs` | the interface struct, base lists, forwarding members, default method templates |
| `qml.rs` | reject interface types |
| `lsp.rs` | definition of interface members |
| `runtime/cute/runtime.h` | `Any`, `Nullable<Any>`, `held`, `deref` |

## Depends on

- Run-time checks merged: `Any` uses `cute::Watch`.
- Generic functions G1 for `<T: Iface>`.
- The module design: conforming headers include the interface's header, and
  conformance must be visible to importers.
- The object-list design: `[Store]` is a list of interface values. A value in it
  is checked, unlike a plain object pointer in a list, so this design does not
  need that work, but that design should say whether `[Store]` follows it.
- The testing design for `test` blocks; the example above uses `main`.

## Risks

- One type with two lifetime behaviours. The table in "Values and ownership"
  must be in `SYNTAX.md`, and the run-time message should name the interface.
- `Greeter(SqlUsers())` deletes the object when the last copy goes. A raw
  reference taken from it through `self` inside the object can outlive that;
  it is checked, so the failure is a message.
- Non-const interface methods change what a `let` struct can call.
- Name clashes with the large `QWidget` surface are likely (`name`, `size`,
  `update`). The `cute_get_` prefix protects properties; methods are reported.

## What was measured

`iface.h`, `i1.cpp`, `i2.cpp`, built with g++ 15.2 and clang 21.1, address,
leak and undefined-behaviour sanitizers, real moc from Qt 6.10.2. Output of
`i1` on both:

```
1 items
classes alive: 0
1 items
2 items
objects alive: 0
1 items
kept by its parent: 1
objects alive: 0
1 items
cute: used a borrowed object that was already deleted
```

Output of `i2`:

```
in context: 0
sender: 0
sender: 0
reads as gone
generic base works with moc / NameRepo
cute: used a borrowed object that was already deleted
```

The first `g1.cpp` build also showed that a default method template taking
`const Self &` cannot call the interface's methods, so it takes `Self &`.

Not prototyped: `async` methods in an interface, and name clashes with Qt.

## Steps

### I1. Declarations, conformance, generic use

Depends on: generic functions G1.

```cute
interface Shape {
    fn area() -> Int
    fn describe() -> String { "area {area()}" }
}
struct Square: Shape {
    side: Int
    fn area() -> Int { side * side }
}
class Dot: Shape {
    fn area() -> Int { 1 }
    fn describe() -> String { "dot" }
}
fn show<T: Shape>(s: T) { print(s.describe()) }
fn main() {
    show(Square(3))
    show(Dot())
}
```

Expected output: `area 9`, `dot`. Fail case: a missing `area` gives the first
message in the table.

### I2. Interface values holding classes

Depends on: I1, merged run-time checks. Test: the DI program above with
`FakeUsers`; expected `hello ada, who?, asked 2`; clean under
`CUTE_SANITIZE`.

### I3. Interface values holding objects

Depends on: I2.

```cute
interface Named { fn label() -> String }
object Db: QObject, Named {
    fn label() -> String { "db" }
    deinit { print("gone") }
}
class Holder {
    var n: Named
    init(n: Named) { self.n = n }
}
fn main() {
    if true {
        let h = Holder(Db())
        print(h.n.label())
    }
    var d: owned Db? = Db()
    let h = Holder(d!)
    d = null
    print(h.n.label())
}
```

Expected: stdout `db`, `gone`, `gone`, then stderr
`cute: used a borrowed object that was already deleted`. Fail case: the `make`
function above.

### I4. Properties and nullable values

Depends on: I2. Program: `interface Named { prop name: String }`, met by a class
field and an object `prop`; a `[Named]` with one of each prints both names; a
`Named?` that is null takes the `??` branch.

### I5. Signals

Depends on: I3.

```cute
interface Feed { signal updated(n: Int)  fn poke() }
object Ticker: QObject, Feed {
    signal updated(n: Int)
    fn poke() { updated(7) }
}
fn main() {
    let t = Ticker()
    let f: Feed = t
    on f.updated(n) { print("got {n}") }
    f.poke()
}
```

Expected output: `got 7`. Fail case: a `class` conforming to `Feed`.

### I6. Qt limits

Depends on: I3. Fail cases for a name clash on a `QWidget`, an interface type in
an `@invokable` signature of a QML program, and a binding that reads an
interface property.

### I7. Async methods

Depends on: I3. `interface Loader { async fn load() -> Int }` met by a class
and an object; `await` through the value prints both results. Deleting the
borrowed object while it waits stops the caller, as `async fn` of an object does
today.
