# Cute language guide

This guide covers the language by topic. It is for someone who has done
`docs/TUTORIAL.md`. Each section says what a feature is for, how it works, and
shows a program that runs with its output. Most sections also show a common
mistake and the message the compiler prints for it.

The rules are in `docs/SYNTAX.md`. This guide does not repeat them. Where a rule
is subtle, the section names the topic to look up.

Programs in this guide are in `docs/samples`. `scripts/check_docs.sh`, which
`make docs-test` runs, builds and runs each one and compares its output with the
output shown here.

## Values and types

Values have one of these types: `Int` (64-bit whole number), `Int32` (32-bit,
used where Qt wants an `int`), `Float` (64-bit number with a fraction), `Bool`,
`String`, lists `[T]`, maps `[K: V]`, sets `Set<T>`, and objects and structs
of your own.

`Int` division drops the fraction. `Int(x)` cuts a `Float` to a whole number,
and `Float(n)` turns an `Int` into a `Float`. Arithmetic on `Int` wraps around at
the largest value, as the sample shows. A `Float` is never converted to an `Int`
by itself.

```cute sample=g_values
fn main() {
    let count: Int = 42
    print("{count / 5} remainder {count % 5}")
    print("Int(7.9) = {Int(7.9)}")
    print("Float(3) / 2 = {Float(3) / 2.0}")
    let small: Int32 = 7
    print("Int32 times two = {small * 2}")
    print("max {max(3, 9)}, min {min(3, 9)}, abs {abs(-4)}")
    let big = 9223372036854775807
    print("wraps: {big + 1}")
    print("{1_000_000 + 0x2A}")
    let ok: Bool = count > 40 && !false
    print("ok = {ok}")
}
```

```text output=g_values
8 remainder 2
Int(7.9) = 7
Float(3) / 2 = 1.5
Int32 times two = 14
max 9, min 3, abs 4
wraps: -9223372036854775808
1000042
ok = true
```

Common mistake: a `Float` given where an `Int` is expected.

```cute sample=g_values_mistake
fn main() {
    let x: Int = 1.5
    print("{x}")
}
```

```text error=g_values_mistake
g_values_mistake.cute:2:18: error: expected `Int`, found `Float`; `Int(x)` converts it
  2 |     let x: Int = 1.5
    |                  ^^^
```

## Null, `?.`, `??` and `!`

A type with `?` after it can be `null`: `String?` is a text or nothing. Three
operators handle it.

- `a?.b` reads `b` when `a` is not `null`, and gives `null` otherwise. The `?.`
  covers only the member right after it, so a longer chain writes `?.` at each
  step.
- `a ?? b` gives `a`, or `b` when `a` is `null`.
- `a!` gives the value, and stops the program with a message when `a` is `null`.

`if let n = a` is the safe way to use the value in a block.

```cute sample=g_null
fn describe(name: String?) -> String {
    if let n = name {
        "name {n}"
    } else {
        "no name"
    }
}

fn main() {
    var nick: String? = null
    print(describe(nick))
    print("{nick ?? "anonymous"}")
    nick = "cute"
    print(describe(nick))
    print("length {nick!.length()}")

    let names: [String] = []
    let first: String? = names.first()
    print("first is null: {first == null}")
    print("size or 0: {first?.length() ?? 0}")
}
```

```text output=g_null
no name
anonymous
name cute
length 4
first is null: true
size or 0: 0
```

Common mistake: calling a method on a nullable value. The compiler stops at
that call, as the tutorial shows in chapter 11.

```cute sample=t11_null
fn main() {
    var note: String? = null
    print(note.length())
}
```

```text error=t11_null
t11_null.cute:3:11: error: `note` may be null
  3 |     print(note.length())
    |           ^^^^
t11_null.cute:3:11: error: expected `String`, found `Int`
  3 |     print(note.length())
    |           ^^^^^^^^^^^^^
```

## Strings

`String` text is UTF-8. It has these uses:

- `"..."` with `{expr}` inside puts values into the text.
- `"""` starts a text over several lines. The indentation of the closing quotes
  is removed from each line.
- `r"..."` is a raw text with no escapes and no interpolation, for patterns and
  paths.
- Methods: `trimmed`, `split`, `startsWith`, `contains`, `repeated`,
  `rightJustified`, `length`, `toUpper` and `toInt`, which gives a `null` when
  the text is not a number.
- `String.number(n, base)` turns a number into text.

`replace` changes the variable it is called on and gives nothing back. The
variable must be a `var`.

```cute sample=g_strings
fn main() {
    let name = "Ada"
    print("Hello, {name}! {name.length()} letters")

    let poem = """
        roses
          are red
        """
    print(poem)

    let pattern = r"(\d+)-(\d+)"
    print(pattern)

    print("  padded  ".trimmed() + "|")
    print("pieces: {"a,b,,c".split(",").size()}")
    print("-".repeated(10))
    print("{7}".rightJustified(2, QChar(48, 0)))
    print(String.number(255, 16))

    var path = "a\\b"
    path.replace("\\", "/")
    print(path)

    print("{"ab" == "ab"} {"abc".startsWith("ab")} {"abc".contains("z")}")
}
```

```text output=g_strings
Hello, Ada! 3 letters
roses
  are red
(\d+)-(\d+)
padded|
pieces: 4
----------
07
ff
a/b
true true false
```

Common mistake: using the result of `replace`, which gives nothing.

```cute sample=g_strings_mistake
fn main() {
    var path = "a\\b"
    let fixed = path.replace("\\", "/")
    print(fixed)
}
```

```text error=g_strings_mistake
g_strings_mistake.cute:3:17: error: this expression has no value
  3 |     let fixed = path.replace("\\", "/")
    |                 ^^^^^^^^^^^^^^^^^^^^^^^
```

## Lists, maps and sets

A list `[T]` keeps order and allows repeats. `append`, `prepend`, `insert`,
`removeAt`, `sort(|a, b| ...)` and `removeIf(|x| ...)` change it in place.
`map`, `filter` and `sorted` give a new list.

`xs.first()`, `xs.last()` and `xs.value(i)` give `null` when there is nothing
there. `xs[i]` stops the program when `i` is outside the list.

A map `[K: V]` is a hash table. `m[k]` gives `null` for a missing key. `keys()`
and `values()` give lists, and their order is not fixed, so sort them when a
program prints them.

A set `Set<T>` keeps each value once. An empty set is written `[]` where a
`Set<T>` is expected.

```cute sample=g_collections
fn main() {
    var xs = [3, 1, 2]
    xs.append(5)
    xs.prepend(9)
    print("size {xs.size()}, first {xs.first() ?? 0}, last {xs.last() ?? 0}")

    let doubled = xs.map(|x| x * 2)
    let evens = xs.filter(|x| x % 2 == 0)
    print("doubled {doubled.size()}, evens {evens.size()}")

    xs.sort(|a, b| a < b)
    print("sorted in place: {xs.map(|x| "{x}").join(" ")}")
    xs.removeIf(|x| x > 4)
    print("after removeIf: {xs.map(|x| "{x}").join(" ")}")
    print("value(10) is null: {xs.value(10) == null}")

    var ages: [String: Int] = ["Ada": 36]
    ages["Grace"] = 85
    for key in ages.keys().sorted() {
        print("{key} is {ages[key] ?? 0}")
    }
    print("has Linus: {ages.contains("Linus")}")

    var seen: Set<Int> = []
    seen.insert(4)
    seen.insert(4)
    print("set size {seen.size()}")

    var total = 0
    for i in 1..=4 {
        total += i
    }
    print("total {total}")
}
```

```text output=g_collections
size 5, first 9, last 5
doubled 5, evens 1
sorted in place: 1 2 3 5 9
after removeIf: 1 2 3
value(10) is null: true
Ada is 36
Grace is 85
has Linus: false
set size 1
total 10
```

Common mistake: an index past the end of a list. This program prints the first
element, then stops at the second `print`:

```cute sample=g_collections_mistake
fn main() {
    let xs = [1, 2]
    print("{xs[1]}")
    print("{xs[5]}")
}
```

```text output=g_collections_mistake
2
```

```text error=g_collections_mistake
cute: index 5 is outside a list of 2
```

The exit code is 134, the code of an abort.

## Control flow and `match`

`if` and `match` are expressions, so each gives a value. The last expression of
a block is its value. `for x in list` visits each element, `for i in 0..n`
stops before `n`, and `for i in 0..=n` includes `n`. `while` runs while its
condition holds. `break` and `continue` work in loops.

`match` picks one arm for a value. An enum arm can take the data of the case
and name it. Use `_` for the rest. The arms must cover every case.

```cute sample=g_control
enum Shape {
    Square(side: Int)
    Rect(w: Int, h: Int)
    Empty
}

fn area(s: Shape) -> Int {
    match s {
        Square(side) => side * side
        Rect(w, h) => w * h
        Empty => 0
    }
}

fn label(n: Int) -> String {
    match n {
        0 => "zero"
        1 => "one"
        _ => "many"
    }
}

fn main() {
    let n = 7
    let size = if n > 5 { "big" } else { "small" }
    print("n is {size}")

    for i in 0..10 {
        if i % 2 == 0 {
            continue
        }
        if i > 6 {
            break
        }
        print("odd {i}")
    }

    var countdown = 3
    while countdown > 0 {
        countdown -= 1
    }
    print("countdown {countdown}")

    print("{area(Shape.Square(side: 3))} {area(Shape.Rect(w: 2, h: 5))} {area(Shape.Empty)}")
    print("{label(0)} {label(1)} {label(42)}")
}
```

```text output=g_control
n is big
odd 1
odd 3
odd 5
countdown 0
9 10 0
zero one many
```

Common mistake: an arm missing for one case of an enum.

```cute sample=g_control_mistake
enum Shape {
    Square(side: Int)
    Empty
}

fn area(s: Shape) -> Int {
    match s {
        Square(side) => side * side
    }
}

fn main() {
    print("{area(Shape.Empty)}")
}
```

```text error=g_control_mistake
g_control_mistake.cute:7:11: error: match is not exhaustive: missing `Empty`
  7 |     match s {
    |           ^
```

## Functions and closures

A function is declared with `fn`, and its parameters have types. A function
value has a type such as `fn(Int) -> Int`. A function name can be passed where
a function value is expected, as `square` is passed to `twice`.

A closure is written `|x| x + 1`, with the parameter types optional when they
are clear. A closure can read the variables around it. A `let` variable is
copied into a closure. A closure that is stored in a field or a list must not
use a `var` variable of the function that made it.

A value in a list or a map is called like a function: `ops["sq"]!(7)`.

```cute sample=g_functions
fn twice(f: fn(Int) -> Int, x: Int) -> Int {
    f(f(x))
}

fn square(n: Int) -> Int {
    n * n
}

struct Counter {
    var total: Int = 0
}

class Ops {
    let table: [String: fn(Int) -> Int]
    init() {
        table = ["sq": square, "inc": |n| n + 1]
    }
}

fn main() {
    let base = 10
    let addBase = |n: Int| n + base
    print("addBase {addBase(5)}")
    print("twice square {twice(square, 3)}")
    print("twice closure {twice(addBase, 0)}")

    let ops = Ops()
    print("sq 7 = {ops.table["sq"]!(7)}")
    print("inc 7 = {ops.table["inc"]!(7)}")

    let scale: fn(Int) -> Int = |n| n * 3
    print("scale 4 = {scale(4)}")
    print("last square {[1, 2, 3].map(square).last() ?? 0}")
}
```

```text output=g_functions
addBase 15
twice square 81
twice closure 20
sq 7 = 49
inc 7 = 8
scale 4 = 12
last square 9
```

Common mistake: storing a closure that uses a `var` local.

```cute sample=g_functions_mistake
fn main() {
    var x = 1
    let show: fn() = || print("x is {x}")
    show()
}
```

```text error=g_functions_mistake
g_functions_mistake.cute:3:38: error: closure captures `x`, which is a `var`; copy it into a `let` first
  3 |     let show: fn() = || print("x is {x}")
    |                                      ^
```

## Structs

A `struct` is a value type. Assigning it copies it, and each copy has its own
fields. A struct has fields with types and optional defaults, and methods
declared with `fn` inside it. A method that changes a field works on the value
it is called on. The sample shows `items[0].done = true` changing a list
element in place, and `copy` changing only the copy.

```cute sample=g_structs
struct Point {
    x: Int
    y: Int

    fn manhattan() -> Int {
        abs(x) + abs(y)
    }

    fn moved(dx: Int) -> Point {
        Point(x: x + dx, y: y)
    }
}

struct Item {
    title: String
    done: Bool = false
}

fn main() {
    let p = Point(x: 3, y: -4)
    print("manhattan {p.manhattan()}, moved {p.moved(2).x}, still {p.x}")

    var items = [Item(title: "buy milk"), Item(title: "write report")]
    items[0].done = true
    print("first done: {items[0].done}, second done: {items[1].done}")

    var copy = items[1]
    copy.done = true
    print("copy done: {copy.done}, list still: {items[1].done}")
}
```

```text output=g_structs
manhattan 7, moved 5, still 3
first done: true, second done: false
copy done: true, list still: false
```

Common mistake: changing a field of a `let` value.

```cute sample=g_structs_mistake
struct Point {
    x: Int
    y: Int
}

fn main() {
    let p = Point(x: 1, y: 2)
    p.x = 5
    print("{p.x}")
}
```

```text error=g_structs_mistake
g_structs_mistake.cute:8:5: error: cannot change `p`: it is not declared with `var`
  8 |     p.x = 5
    |     ^
```

## Classes

A `class` is a reference type. Assigning it shares the one instance, and the
instance is freed when the last name for it goes away. Use an `object` when you
need Qt's properties, signals and parents.

The sample shows `b` and `a` being the same instance, so a call through `b`
changes what `a` sees.

```cute sample=g_classes
class Counter {
    var n: Int = 0

    fn bump() -> Int {
        n += 1
        n
    }
}

fn main() {
    let a = Counter()
    let b = a
    a.bump()
    b.bump()
    print("a = {a.n}, b = {b.n}, same object: {a == b}")

    let other = Counter()
    other.bump()
    print("other = {other.n}, same object: {a == other}")
}
```

```text output=g_classes
a = 2, b = 2, same object: true
other = 1, same object: false
```

Common mistake: assuming `let b = a` copies a class instance. The output above
shows that it does not. Also, a name made with `let` cannot be given a new
instance, as this program shows:

```cute sample=g_classes_mistake
class Counter {
    var n: Int = 0
}

fn main() {
    let c = Counter()
    c = Counter()
    print("{c.n}")
}
```

```text error=g_classes_mistake
g_classes_mistake.cute:7:5: error: cannot change `c`: it is not declared with `var`
  7 |     c = Counter()
    |     ^
```

## Objects, properties and signals

An `object` derives from a Qt class, here `QObject`, and gets Qt's features:
properties, signals, a parent, and deletion through its parent.

- `prop name: Type = value` declares a property. Assigning it emits
  `nameChanged`.
- `signal name(arg: Type)` declares a signal. Calling `name(...)` sends it.
- `on name(arg) { ... }` inside the object handles its own signal.
- `on obj.signal(arg) { ... }` outside it handles another object's signal. The
  handler stops when `obj` is deleted.
- `.connect(closure)` on a signal gives a `Connection`, and `disconnect()` ends
  the handler.
- `deinit { ... }` runs when the object is deleted.

The sample sends `reached` when the temperature reaches the target. The
`heatingChanged` handler is disconnected in the middle of the program.

```cute sample=g_objects
object Thermostat: QObject {
    prop target: Float = 20.0
    prop current: Float = 18.0
    prop heating: Bool = false

    signal reached(temp: Float)

    fn tick() {
        if current < target {
            current += 1.0
        }
        if current >= target {
            reached(current)
        }
    }

    on currentChanged {
        heating = current < target
    }
}

fn main() {
    let t = Thermostat()
    on t.reached(temp) {
        print("reached {temp}")
    }
    let link = t.heatingChanged.connect(|| print("heating is {t.heating}"))

    t.tick()
    t.tick()
    link.disconnect()
    t.target = 22.0
    t.tick()
    t.tick()
    print("heating {t.heating}")
}
```

```text output=g_objects
heating is true
heating is false
reached 20
reached 22
heating false
```

Common mistake: a handler for `destroyed` on the object itself. The object's
fields are gone when `destroyed` is sent, so the compiler points to `deinit`.

```cute sample=g_objects_mistake
object Door: QObject {
    on destroyed {
        print("bye")
    }
}

fn main() {
    let d = Door()
    print("ok")
}
```

```text error=g_objects_mistake
g_objects_mistake.cute:2:5: error: `destroyed` is emitted after the fields are gone; use `deinit`
  2 |     on destroyed {
    |     ^^^^^^^^^^^^
```

## Ownership and memory

Every object has one owner. The owner deletes the object.

- An `owned` variable, field or list element owns its object. When the variable
  goes out of scope, the object is deleted. When an object is deleted, its
  `deinit` runs first, then the elements of its `owned` lists are deleted.
- A child is an object whose parent is another object. The parent deletes it.
  A `child` field is made with `parent: self`.
- A `weak` reference does not keep the object alive. It reads `null` after the
  object is deleted.
- A name with none of these words borrows the object.

The sample uses an `owned` list in a `Shelf`. `takeFirst()` moves an element out
of the list, and the local that receives it then owns it. The output shows the
order: `taken` is declared last, so it is deleted first. Then the shelf runs its
`deinit`, and its list deletes `pear`.

```cute sample=g_ownership
object Item: QObject {
    prop name: String = ""

    deinit {
        print("gone {name}")
    }
}

object Shelf: QObject {
    var items: [owned Item] = []

    deinit {
        print("shelf gone")
    }

    fn add(name: String) {
        items.append(Item(name: name))
    }
}

fn main() {
    let shelf = Shelf()
    shelf.add("apple")
    shelf.add("pear")
    print("shelf has {shelf.items.size()} items")

    let taken = shelf.items.takeFirst()!
    print("took {taken.name}")
    {
        let scoped = Item(name: "scoped")
        print("in scope: {scoped.name}")
    }
    print("end of main")
}
```

```text output=g_ownership
shelf has 2 items
took apple
in scope: scoped
gone scoped
end of main
gone apple
shelf gone
gone pear
```

The mistakes for ownership are in the tutorial, chapter 11. An object field with
no owner:

```cute sample=t11_owner_field
object TaskList: QObject {
    prop count: Int = 0
}

object Board: QObject {
    var list: TaskList = TaskList()
}

fn main() {
    let b = Board()
    print("{b.list.count}")
}
```

```text error=t11_owner_field
t11_owner_field.cute:6:9: error: object-typed field needs `owned`, `child` or `weak`
  6 |     var list: TaskList = TaskList()
    |         ^^^^
```

Giving away a value and then using it:

```cute sample=t11_moved
object Store: QObject {
    prop count: Int = 0
}

object Window: QObject {
    owned var store: Store? = null

    init(s: owned Store) {
        store = s
        print("{s.count}")
    }
}

fn main() {
    let w = Window(s: Store())
    print("{w.store!.count}")
}
```

```text error=t11_moved
t11_moved.cute:10:17: error: `s` was moved and can no longer be used
  10 |         print("{s.count}")
     |                 ^
```

A new object that a statement does not keep:

```cute sample=t11_kept
object Item: QObject {
    prop name: String = ""
}

fn main() {
    var kept: Item? = null
    kept = Item(name: "kept")
    print("{kept?.name}")
}
```

```text error=t11_kept
t11_kept.cute:7:12: error: `kept` would refer to a new object, which is deleted at the end of its statement; keep it in a `let` first
  7 |     kept = Item(name: "kept")
    |            ^^^^^^^^^^^^^^^^^^
t11_kept.cute:8:13: error: `kept?.name` may be null
  8 |     print("{kept?.name}")
    |             ^^^^^^^^^^
```

## Generics

A function or a class can take type parameters, written in angle brackets:
`fn first<T>(xs: [T]) -> T?`. The compiler finds `T` from the arguments, or you
write it as in `first<Int>([])`.

A constraint limits what `T` can do. `Comparable` allows `<` and `>`, `Hashable`
allows map keys, `Printable` allows interpolation, and `Equatable` allows `==`.
Without a constraint, a `T` can be passed on and stored, and nothing else.

```cute sample=g_generics
fn first<T>(xs: [T]) -> T? {
    xs.first()
}

fn largest<T: Comparable>(xs: [T]) -> T? {
    if xs.isEmpty() {
        return null
    }
    var best = xs[0]
    for x in xs {
        if x > best {
            best = x
        }
    }
    best
}

class Box<T> {
    var item: T

    init(item: T) {
        self.item = item
    }

    fn get() -> T {
        item
    }
}

fn main() {
    print("first of names: {first(["Ada", "Grace"]) ?? "none"}")
    print("largest: {largest([3, 9, 4]) ?? 0}")
    print("largest word: {largest(["pear", "apple"]) ?? ""}")
    let b = Box(item: 2.5)
    print("box holds {b.get()}")
    let none = first<Int>([])
    print("empty is null: {none == null}")
}
```

```text output=g_generics
first of names: Ada
largest: 9
largest word: pear
box holds 2.5
empty is null: true
```

Common mistake: using an operator on `T` with no constraint.

```cute sample=g_generics_mistake
fn add<T>(a: T, b: T) -> T {
    a + b
}

fn main() {
    print("{add(1, 2)}")
}
```

```text error=g_generics_mistake
g_generics_mistake.cute:2:5: error: `+` does not work on `T` and `T`
  2 |     a + b
    |     ^^^^^
```

## Interfaces

An `interface` lists methods, properties and signals that a type must have. A
type declares that it conforms after the colon. A method with a body in the
interface is a default that a type may replace.

An interface can be a type: `[Store]` holds values of two different classes. It
can also be a constraint, as `fn fill<T: Store>(s: T, ...)` shows.

```cute sample=g_interfaces
interface Store {
    fn add(item: String)
    fn count() -> Int
    fn summary() -> String {
        "{count()} items"
    }
}

class MemoryStore: Store {
    var items: [String] = []

    fn add(item: String) {
        items.append(item)
    }

    fn count() -> Int {
        items.size()
    }
}

class LoudStore: Store {
    var items: [String] = []

    fn add(item: String) {
        items.append(item.toUpper())
    }

    fn count() -> Int {
        items.size()
    }

    fn summary() -> String {
        "LOUD {count()} items"
    }
}

fn fill<T: Store>(s: T, names: [String]) {
    for n in names {
        s.add(n)
    }
}

fn main() {
    let plain = MemoryStore()
    let loud = LoudStore()
    fill(plain, ["milk", "eggs"])
    fill(loud, ["milk"])
    let stores: [Store] = [plain, loud]
    for s in stores {
        print(s.summary())
    }
}
```

```text output=g_interfaces
2 items
LOUD 1 items
```

Common mistake: a class that declares it conforms but misses a method.

```cute sample=g_interfaces_mistake
interface Store {
    fn add(item: String)
    fn count() -> Int
}

class MemoryStore: Store {
    fn add(item: String) {
    }
}

fn main() {
    let s = MemoryStore()
    s.add("x")
}
```

```text error=g_interfaces_mistake
g_interfaces_mistake.cute:6:7: error: `MemoryStore` does not have `count() -> Int`, which `Store` requires
  6 | class MemoryStore: Store {
    |       ^^^^^^^^^^^
```

## Errors

Use `Result<T, E>` for an operation that can fail. `Ok(v)` and `Err(e)` build
one, and `match` takes it apart. `e?` returns the `Err` from the function early,
and only works in a function that returns a `Result`. `e else { fallback }`
gives the value or the fallback.

```cute sample=g_errors
enum ConfigError {
    Missing(key: String)
    BadNumber(text: String)
}

fn readPort(text: String) -> Result<Int, ConfigError> {
    let n = text.toInt()
    if n == null {
        return Err(ConfigError.BadNumber(text))
    }
    Ok(n!)
}

fn loadPort(settings: [String: String]) -> Result<Int, ConfigError> {
    if let text = settings["port"] {
        let port = readPort(text)?
        return Ok(port)
    }
    Err(ConfigError.Missing("port"))
}

fn describe(r: Result<Int, ConfigError>) -> String {
    match r {
        Ok(port) => "port {port}"
        Err(ConfigError.Missing(key)) => "missing {key}"
        Err(ConfigError.BadNumber(text)) => "not a number: {text}"
    }
}

fn main() {
    print(describe(loadPort(["port": "8080"])))
    print(describe(loadPort(["port": "eighty"])))
    print(describe(loadPort([:])))
    let fallback: Int = loadPort(["port": "x"]) else { 80 }
    print("fallback {fallback}")
}
```

```text output=g_errors
port 8080
not a number: eighty
missing port
fallback 80
```

Common mistake: `?` in a function whose result is not a `Result`.

```cute sample=g_errors_mistake
fn parse(text: String) -> Int {
    let n = text.toInt()?
    n
}

fn main() {
    print("{parse("4")}")
}
```

```text error=g_errors_mistake
g_errors_mistake.cute:2:13: error: `?` needs a `Result`, found `Int?`
  2 |     let n = text.toInt()?
    |             ^^^^^^^^^^^^
```

## Async and `await`

An `async fn` can pause at `await` without blocking the event loop. `await sleep(ms)`
waits for a time. `await obj.signal` waits for the next emission of a signal.
`async fn main` starts the event loop for the program. An `async fn` is called
with `await` to get its result.

Emit a signal from the event loop when you want `await` to see it. A signal
sent before the `await` starts is missed, so the sample uses `QTimer.singleShot`.

```cute sample=g_async
async fn fetchLater(name: String, ms: Int) -> String {
    await sleep(ms)
    "{name} ready"
}

object Job: QObject {
    signal done()

    fn start() {
        QTimer.singleShot(0, self, || done())
    }
}

async fn main() {
    let first = await fetchLater("first", 20)
    print(first)

    let job = Job()
    job.start()
    await job.done
    print("job finished")

    let names = [await fetchLater("a", 1), await fetchLater("b", 1)]
    print(names.join(", "))
}
```

```text output=g_async
first ready
job finished
a ready, b ready
```

Common mistake: using the result of an `async` call as a plain value.

```cute sample=g_async_mistake
async fn fetchLater(name: String, ms: Int) -> String {
    await sleep(ms)
    name
}

async fn main() {
    let text: String = fetchLater("a", 1)
    print(text)
}
```

```text error=g_async_mistake
g_async_mistake.cute:7:24: error: expected `String`, found `un-awaited String`
  7 |     let text: String = fetchLater("a", 1)
    |                        ^^^^^^^^^^^^^^^^^^
```

## Background jobs

`background f(x)` runs a function on another thread and gives a handle to the
job. `await job` gives the result, or `null` when the job was cancelled.
`job.cancel()` asks it to stop, and a cancelled job gives no result.

A function that sends pieces while it runs takes a `Sink<T>` as its last
parameter. `background` on it gives a stream. `await s.next()` gives the pieces
queued so far, and `null` when the job has ended.

Only values that can cross a thread may go in and come out: numbers, text,
lists, maps and structs of those. Objects and widgets may not.

```cute sample=g_background
fn words(text: String) -> Int {
    text.split(" ").size()
}

fn sumTo(n: Int) -> Int {
    var total = 0
    for i in 1..=n {
        total += i
    }
    total
}

fn numbers(count: Int, out: Sink<Int>) {
    for i in 0..count {
        if !out.send(i) {
            return
        }
    }
}

async fn main() {
    print("words: {await background words("a b c")}")

    let job = background sumTo(100)
    print("sum: {(await job) ?? -1}")

    let cancelled = background sumTo(10)
    cancelled.cancel()
    print("cancelled: {(await cancelled) ?? -1}")

    let s = background numbers(5)
    var total = 0
    while let batch = await s.next() {
        for x in batch {
            total += x
        }
    }
    print("streamed total: {total}, ended: {await s}")
}
```

```text output=g_background
words: 3
sum: 5050
cancelled: -1
streamed total: 10, ended: true
```

Common mistake: starting a job and dropping its handle. The job is cancelled at
once, so the compiler asks for the handle to be kept or awaited.

```cute sample=g_background_mistake
fn sumTo(n: Int) -> Int {
    n * (n + 1) / 2
}

async fn main() {
    background sumTo(10)
}
```

```text error=g_background_mistake
g_background_mistake.cute:6:5: error: this job is cancelled at once: keep the handle or `await` it
  6 |     background sumTo(10)
    |     ^^^^^^^^^^^^^^^^^^^^
```

## Modules

A program can be split into modules. A library is a CMake target with a module
name, and another target lists it in `USES`. In a file, `import Catalog` then
makes the public types of `Catalog` visible, and `Catalog.Product` names one
explicitly. `private` keeps a declaration inside its module.

A module cannot be a single file, so the complete program for this section is
`examples/15-modules`. It has two libraries, `catalog` and `checkout`, and an
application that uses both. `make examples` builds it and compares its output
with `expected.txt`, which is:

```text
added pear
added saw
1 lines
took pear 40c
2 lines
took saw 900c
no product `kite`
full price: 1880
a price rule: 980
```

The mistake for this section is an import of a module that the target does not
use. The sample is one file, so the module is missing:

```cute sample=g_modules_mistake
import Catalog

fn main() {
    print("hi")
}
```

```text error=g_modules_mistake
g_modules_mistake.cute:1:8: error: unknown module `Catalog`; if it is one of yours, add its target to `USES`. Modules cannot import each other in a cycle
  1 | import Catalog
    |        ^^^^^^^
```

## Qt Widgets

Widgets come from `import Qt.Widgets`. A `tree` block builds them, and their
layouts, in a window object. The sample is the window from the tutorial with a
slider and a label that reads the property of the object.

The sample runs with `--selftest` so that it does not open a window. Without the
flag it shows the window and runs until it is closed.

```cute sample=g_widgets
import Qt.Widgets

object VolumeBox: QWidget {
    prop level: Int = 50

    tree {
        QVBoxLayout {
            QSlider as slider {
                value: level
                on valueChanged(v) { level = v }
            }
            QLabel as label {
                text: "Volume {level}"
            }
            QPushButton as mute {
                text: "Mute"
                on clicked { level = 0 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = VolumeBox()
    if args.contains("--selftest") {
        print("start: {w.level} {w.label.text}")
        w.mute.click()
        print("muted: {w.level} {w.label.text}")
        w.slider.value = 70
        print("slider: {w.level} {w.label.text}")
        return 0
    }
    w.show()
    app.exec()
}
```

```text output=g_widgets
start: 50 Volume 50
muted: 0 Volume 0
slider: 70 Volume 70
```

Common mistake: a label bound to a value that another object owns. The binding
is refused. Set the text in a handler instead, as the tutorial does in chapter 9:

```cute sample=t11_binding
import Qt.Widgets

object Store: QObject {
    prop remaining: Int = 0
}

object Window: QWidget {
    owned let store: Store

    tree {
        QLabel as status {
            text: "{store.remaining} left"
        }
    }

    init(s: owned Store) {
        self.store = s
    }
}

fn main() {
    let w = Window(s: Store())
    print(w.status.text)
}
```

```text error=t11_binding
t11_binding.cute:12:21: error: binding reads `store.remaining` through a reference that can change
  12 |             text: "{store.remaining} left"
     |                     ^^^^^^^^^^^^^^^
```

## QML

QML is the declarative language that Qt Quick uses for user interfaces. A Cute
object can be shown to QML with `@qml`, and its properties, signals and
`@invokable` methods can be used from the QML file.

The complete program is `examples/09-qml-counter`. `counter.cute` holds the
`Counter` object, and `Main.qml` creates one and calls its methods. The object
prints each change of `value`, so the output is:

```text
value = 2
value = 4
value = 0
```

Common mistake: an `@invokable` method with an `owned` parameter. QML cannot
keep what it passes, so the compiler refuses it:

```cute sample=g_qml_mistake
import Qt.Quick

@qml
object Backend: QObject {
    @invokable fn take(item: owned QObject) {
        print("took")
    }
}

fn main() {
    print("hi")
}
```

```text error=g_qml_mistake
g_qml_mistake.cute:5:19: error: parameter `item` of `Backend.take` has the type `owned QObject`, which QML cannot use; QML keeps what it passes, so take a borrowed `T`
  5 |     @invokable fn take(item: owned QObject) {
    |                   ^^^^
```

## Plain Qt items

Some Qt classes are not `QObject`s, and their owners are known to the compiler.
`QGraphicsItem` is one of them. An `object` can derive from it, and its
`boundingRect` and `paint` overrides describe how it looks.

A scene owns the items added to it. `scene.clear()` deletes them, and
`scene.removeItem(item)` gives the item back as an `owned` result, which must be
kept if the item is still needed.

```cute sample=g_items
import Qt.Widgets

object Dot: QGraphicsItem {
    override fn boundingRect() -> QRectF {
        QRectF(0.0, 0.0, 4.0, 4.0)
    }

    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {
        painter.drawEllipse(boundingRect())
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let scene = QGraphicsScene()
    let dot = Dot()
    dot.setPos(10.0, 20.0)
    scene.addItem(dot)
    print("items {scene.items().size()}, at {dot.x()} {dot.y()}")
    scene.clear()
    print("after clear {scene.items().size()}")
    return 0
}
```

```text output=g_items
items 1, at 10 20
after clear 0
```

Common mistake: using an item after `removeItem` took it away. The compiler
asks for the result to be kept.

```cute sample=g_items_mistake
import Qt.Widgets

object Dot: QGraphicsItem {
    override fn boundingRect() -> QRectF {
        QRectF(0.0, 0.0, 4.0, 4.0)
    }

    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {
        painter.drawEllipse(boundingRect())
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let scene = QGraphicsScene()
    let dot = Dot()
    scene.addItem(dot)
    scene.removeItem(dot)
    print("x {dot.x()}")
    return 0
}
```

```text error=g_items_mistake
g_items_mistake.cute:19:15: error: `dot` was deleted by `removeItem`; keep the result to go on using it
  19 |     print("x {dot.x()}")
     |               ^^^
```

## SQL

`import Qt.Sql` gives the database types. A database is opened with
`QSqlDatabase.addDatabase`, a query runs with `exec`, and `prepare` with
`addBindValue` binds values to the `?` marks. `next()` moves to the next row,
and `value(i)` reads a column.

The sample uses an in-memory SQLite database. Its name is removed at the end,
after the query and the database value have gone out of scope.

```cute sample=g_sql
import Qt.Sql

fn work() {
    var db = QSqlDatabase.addDatabase("QSQLITE", "tasks")
    db.setDatabaseName(":memory:")
    if !db.open() {
        print(db.lastError().text())
        return
    }
    var query = QSqlQuery(db)
    query.exec("create table task(id integer primary key, title text, done integer)")
    query.prepare("insert into task(title, done) values(?, ?)")
    query.addBindValue("buy milk")
    query.addBindValue(0)
    query.exec()
    query.addBindValue("write report")
    query.addBindValue(1)
    query.exec()

    query.exec("select title, done from task order by id")
    while query.next() {
        print("{query.value(0).toString()} done={query.value(1).toInt()}")
    }
}

fn main() {
    let app = QCoreApplication([])
    work()
    QSqlDatabase.removeDatabase("tasks")
    print("connections left: {QSqlDatabase.connectionNames().size()}")
}
```

```text output=g_sql
buy milk done=0
write report done=1
connections left: 0
```

Common mistake: copying a query. A `QSqlQuery` cannot be copied, so naming it
in a second `let` gives it away.

```cute sample=g_sql_mistake
import Qt.Sql

fn main() {
    let q = QSqlQuery()
    let copy = q
    print("{copy.size()} {q.size()}")
}
```

```text error=g_sql_mistake
g_sql_mistake.cute:6:27: error: `q` was moved and can no longer be used
  6 |     print("{copy.size()} {q.size()}")
    |                           ^
```

## Testing

A test file is a `.cute` file with `test` blocks, and `cute_add_test` builds it
into the program's tests. The tutorial's chapter 10 shows the project file and
`make test`. This section gives the sample program and its test file. The test
file tests `g_testing`, so the name of the file is `g_testing_test.cute`.

```cute sample=g_testing
// The function under test, and a program that uses it.

fn clamp(value: Int, low: Int, high: Int) -> Int {
    if value < low {
        return low
    }
    if value > high {
        return high
    }
    value
}

fn main() {
    print("{clamp(15, 0, 10)} {clamp(-3, 0, 10)} {clamp(4, 0, 10)}")
}
```

```text output=g_testing
10 0 4
```

```cute sample=g_testing_test
test "a value inside the range is kept" {
    assert clamp(4, 0, 10) == 4
}

test "a value outside the range moves to the nearest end" {
    assert clamp(15, 0, 10) == 10
    assert clamp(-3, 0, 10) == 0
}

test "the ends are kept" {
    assert clamp(0, 0, 10) == 0
    assert clamp(10, 0, 10) == 10
}
```

The names of the tests that `ctest` runs for this file are:

```text output=g_testing_test
sample_g_testing.g_testing_test.a_value_inside_the_range_is_kept
sample_g_testing.g_testing_test.a_value_outside_the_range_moves_to_the_nearest_end
sample_g_testing.g_testing_test.the_ends_are_kept
```

Common mistake: a `test` block in a file that is not a test file:

```cute sample=g_testing_mistake
test "adds" {
    assert 1 + 1 == 2
}

fn main() {
    print("ok")
}
```

```text error=g_testing_mistake
g_testing_mistake.cute:1:1: error: `test` belongs in a file listed in `cute_add_test`
  1 | test "adds" {
    | ^^^^^^^^^^^
```

## Tools

`cutec` has these commands.

- `cutec compile FILE --out-dir DIR` writes C++ and headers for the files. The
  build with CMake does this step for you.
- `cutec check FILE` checks the files and prints the messages, without building.
  It exits with 0 when the files are correct and 1 when they are not.
- `cutec fmt FILE` rewrites the file in the standard layout. With `--check` it
  only lists the files that would change.
- `cutec lsp` runs the language server on standard input and output. An editor
  starts it, and `scripts/test_lsp.py` tests it.

The formatter on a file with spaces missing:

```sh
cutec fmt --check unformatted.cute
cutec fmt unformatted.cute
```

The first command prints the name of each file that would change, and exits
with 1:

```text
unformatted.cute
```

The second command rewrites the file, which then reads:

```cute
fn main() {
    let x = 1
    print("{x}")
}
```

Check a file without building it:

```sh
cutec check main.cute
```

For a file with no error the command prints nothing and exits with 0.
