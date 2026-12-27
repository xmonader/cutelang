# Function types and closures as values

## The problem

A closure can be a local `let`, an argument to `map`, `filter` or `sorted`, or a
connection. A function type cannot be written, so a program cannot take a
callback, return one, keep one in a field, or choose a strategy from a map.

There is also a bug today. A local closure captures by reference (`[&]`), and a
connection closure may copy it:

```cute
fn hook(n: N) {
    var total = 41
    let add = |x: Int| x + total
    on n.vChanged { print("{add(1)}") }   // accepted by `cutec check`
}
```

The generated code is `QObject::connect(n, &N::vChanged, n, [add]() {...})`.
After `hook` returns, `add` still refers to `total`. Built with
AddressSanitizer it reports `stack-use-after-return ... p1.cute:6`. Step C0
fixes this and is independent of the rest.

## Syntax

```cute
fn(Int, String) -> Bool        // two parameters, Bool result
fn()                           // no parameters, no result
fn(Int) -> Int?                // the result is nullable
(fn(Int) -> Int)?              // the function value is nullable
async fn(String) -> Int        // calling it gives something to `await`
fn(String) -> Result<Int, E>
fn() -> owned QWidget          // a factory
[fn(Int) -> Int]               // list
[String: fn()]                 // map
```

`->` groups to the right: `fn(Int) -> fn(Int) -> Int` returns a function.
Parameters of a function type have no names, defaults or attributes, and cannot
be `owned` in this version.

```cute
object Downloader: QObject {
    var onDone: (fn(String))? = null

    fn start(@stored done: fn(String)) { onDone = done }

    fn finish(body: String) {
        if let f = onDone {
            onDone = null              // safe while `f` runs
            f(body)
        }
    }
}

fn apply(xs: [Int], f: fn(Int) -> Int) -> [Int] { xs.map(f) }   // f is only called

fn adder(n: Int) -> fn(Int) -> Int { |x| x + n }

fn square(x: Int) -> Int { x * x }

fn main() {
    let ops: [String: fn(Int) -> Int] = ["sq": square, "add2": adder(2)]
    var total = 0
    apply([1, 2], |x| {                          // may change `total`
        total += x
        x
    })
    print("{ops["sq"]!(7)} {total}")            // 49 3
}
```

A closure takes its parameter types, and whether it is `async` or may use `?`,
from the expected function type. No new expression syntax is needed:

```cute
let load: async fn(String) -> Int = |url| {
    await sleep(1)
    url.size()
}
let parse: fn(String) -> Result<Int, E> = |s| {
    let n = check(s)?
    Ok(n)
}
```

`return` inside a closure returns from the closure. `?` is allowed when the
expected result type is a `Result`. `await` is allowed when the expected type is
`async fn`.

A field, list element or map value of function type is called like a function:
`self.onPick(3)`, `ops["sq"]!(7)`. `x.name(...)` looks for a method first and
then for a field with a function type. A nullable one needs `if let` or `!`.

A function or method name used as a value gives a function value: `square`,
`repo.save`, `self.refresh`. Default arguments are not part of it. For an
overloaded Qt method the expected type picks one, and it is an error when none
or several fit. `repo.save` captures `repo` exactly as `|x| repo.save(x)` would.

## Two kinds of closure

A closure is either local or stored.

| Kind | Where it comes from | Captures | C++ |
|------|--------------------|----------|-----|
| local | `let f = \|x\| ...` with no type; an argument to a parameter without `@stored`; an argument to `map`, `filter`, `sorted` | by reference, `var` allowed and writable | `[&]` lambda |
| stored | a `let` or `var` with a function type, a field, list element, map value, return value, an argument to a `@stored` parameter | by copy, rules below | `[captures]` lambda in a `cute::Fn` |

A parameter of function type is local by default: the function may call it, or
pass it to another such parameter. To keep it, mark it `@stored`. This is what
makes `total += x` above legal, and it keeps every existing closure as it is.

An `async fn` can run after its caller has moved on, so every function-typed
parameter of an `async fn` must be `@stored`.

`let f = |x| ...` stays a local closure. Using it where a stored one is needed
is an error that says how to fix it.

## What a stored closure captures

| Captured | Held as | If the object is gone when called |
|----------|---------|-----------------------------------|
| number, `String`, struct, enum, list, map, set | copy taken at creation | |
| `var` local | error | |
| `class` instance (local or parameter) | `shared_ptr` copy, keeps it alive | |
| `weak C?` of a class (new) | `std::weak_ptr` | reads null |
| `self` of an `object` | `cute::Checked<Self>` | stops with a message |
| `self` of a `class` | `std::weak_ptr`, locked for the length of the call | stops with a message |
| `self` of a `struct` | error: copy what is needed into a `let` | |
| borrowed or `owned` QObject (local, parameter) | `cute::Checked<T>`, ownership stays where it was | stops with a message |
| nullable or `weak` QObject | `cute::Weak<T>` | reads null |
| object that is not a QObject | error | |
| function value, interface value | copy | by its own rules |
| local closure | error | |

Rules behind the table:

- Stored closures never take ownership of an `owned` object. Moving an owner
  into a closure would make the closure a hidden owner with no written type.
- Objects that are not QObjects are refused because one that Qt created itself
  has no liveness token, so a later call could not be checked.
- `self` is never held strongly. This gives the same behaviour for objects and
  classes and removes the most common cycle. To keep an instance alive on
  purpose, name it first: `let me = self` and capture `me`.
- `self` of a class cannot be captured in `init`: `weak_from_this()` is empty
  until construction ends.

A struct, list or map that is copied into a closure is a snapshot. Changing the
original afterwards is not seen.

## Cycles

Objects cannot form ownership cycles this way, because no capture owns an
object. Class instances can, since a class can already refer to itself through
a field today.

The compiler reports the cases it can see in one statement: a stored closure or
method value that strongly captures `x` and is assigned to a field of `x`, added
to a list or map in a field of `x`, or passed to a `@stored` parameter of a
method of `x`.

```cute
let a = Node("a")
a.describe = || a.name        // error
let w: weak Node? = a
a.describe = || w?.name ?? "gone"   // fine
```

`weak C?` for classes is new. It lowers to `std::weak_ptr<C>`, and reading it
gives `C?`.

Longer cycles (A holds a closure over B, B one over A) are not detected. In
`--checked` builds an optional last step counts live instances per class and
prints the classes that still have instances when `main` returns.

## Generated C++

```cpp
// runtime/cute/runtime.h
template <class Sig> class Fn;
template <class R, class... A> class Fn<R(A...)> {
public:
    Fn() = default;
    Fn(std::nullptr_t) {}
    template <class F> requires(...) Fn(F &&f) : f_(std::make_shared<std::function<R(A...)>>(std::forward<F>(f))) {}
    R operator()(A... args) const {
        const auto keep = f_;   // the call may replace the field that holds us
        if (!keep) fail("called a function value that was never set");
        return (*keep)(std::forward<A>(args)...);
    }
    explicit operator bool() const { return f_ != nullptr; }
private:
    std::shared_ptr<std::function<R(A...)>> f_;
};
```

`(fn())?` is the same `cute::Fn`, empty for null. `cute::Nullable<cute::Fn<S>>`
maps to itself.

```cpp
// let w: weak Window? captured, `self` of an object, a String
onDone = cute::Fn<void(QString)>([cute_self = cute::Checked<Downloader>(this), w, tag](QString body) {
    cute_self->show(w, tag + body);
});

// `self` of a class
describe = cute::Fn<QString()>([cute_weak = weak_from_this()] {
    auto cute_self = cute::alive(cute_weak);
    return cute_self->name;
});

// async closure: captures must be copied into the coroutine frame
load = cute::Fn<QCoro::Task<qint64>(QString)>([tag](QString url) {
    return [](QString tag, QString url) -> QCoro::Task<qint64> { ...co_return n; }(tag, std::move(url));
});
```

The last form matters. A lambda that is itself a coroutine reads its captures
through the lambda object. If the field holding it is cleared while the
coroutine waits, the next read is a use after free. Parameters of an async
closure are passed by value for the same reason, and object captures also go
into the `cute::Guard` of the inner coroutine.

A parameter without `@stored` is also a `const cute::Fn<S> &`. Building one
allocates once per call. A non-owning `cute::FnRef` can replace it later without
a change to the language, and is not needed to ship.

## Effect on existing rules

- Connection closures written at the `on` or `.connect(...)` site keep their
  rules unchanged.
- `sig.connect(f)` also accepts a function value. The context is `self` in an
  object method and the sender elsewhere. Captures inside `f` were fixed when
  `f` was made and are checked at each call.
- A connection closure may copy a local closure only if that closure captures
  nothing. Otherwise it is an error (C0).
- `[|x: Int| x + 1]` with no expected type stays an error, so
  `tests/fail/list_of_closures.cute` keeps passing. With `[fn(Int) -> Int]`
  written, the list is allowed.
- "a closure variable cannot be assigned again" stays for local closures.
  `var f: fn()` can be assigned.
- A returned stored closure that captures an `owned` local is still the
  compile error "returns a borrowed reference to `x`", because it is certain to
  fail. Other cases are left to the run-time check.
- Function values have no `==` and no hash. `contains` on a list of them is an
  error.
- Calling a function value may replace any owned field that some stored closure
  or function used as a value in the module replaces. The compiler applies this
  to lists and generic classes, which still hold plain pointers.
- Not allowed: a `prop` or `signal` parameter of function type, and function
  types in the QML interface. moc and QML cannot carry them.

## Error messages

| Cause | Message |
|-------|---------|
| local closure stored | `` `f` refers to the variables around it, so it cannot be kept; give it a type: `let f: fn(Int) -> Int = ...` `` |
| parameter kept | `` `done` is only valid during this call; mark the parameter `@stored` to keep it `` |
| async parameter | `` a function parameter of an `async fn` must be `@stored` `` |
| `var` captured | `` closure captures `n`, which is a `var`; copy it into a `let` first `` (existing wording) |
| non-QObject captured | `` a stored closure cannot capture `item`: a `QListWidgetItem` cannot be checked later `` |
| cycle | `` `a.describe` would keep `a` alive forever; capture a `weak` reference `` |
| `self` in `init` | `` a stored closure cannot use `self` of a class in `init` `` |
| not set | `` called a function value that was never set `` (run time) |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| Swift-like `(Int) -> Int` | collides with the parentheses needed for `(T)?`, and `fn` already marks functions |
| Plain `std::function` in the generated code | a callback that clears its own field frees the running closure (measured, see below) |
| Infer "stored or not" from the callee body | an edit inside a function would produce errors at its callers, and interface methods have no body |
| Strong capture of class `self` | makes a cycle in the most ordinary subscription code |
| Capture lists (`[weak self]`) | new syntax for what `let w: weak C? = x` already says |
| Move `owned` values into closures | needs a second, move-only function type |
| Silently copy a `var` | the closure would not see later writes, with nothing in the source to show it |

## Compiler changes by file

| File | Change |
|------|--------|
| `ast.rs` | `TypeBase::Fn { is_async, params, ret }`; `TypeBase` for parentheses is dropped at parse time |
| `parser.rs` | `type_ref`: `fn(...)`, `async fn(...)`, `( type )` with `?` |
| `fmt.rs` | print the new type forms |
| `types.rs` | `Ty::Fn` gets `is_async`; a separate `Ty::LocalFn` for local closures, so `borrows()` and `comparable` stay exact; `Weak` accepts classes |
| `symbols.rs` | resolve the new types; `@stored` in `ParamInfo`; reject in props, signals, QML; effects of functions used as values |
| `lower.rs` | `closure()` takes a kind (local, stored, connection) and an expected type; capture table in `lookup`; method and function values; calls through fields; async form; cycle check |
| `borrow.rs` | nothing new: a stored closure's borrow is the union of its captured owners |
| `emit.rs` | include `runtime.h` types in headers; `cute::Fn` in signatures |
| `lsp.rs` | show function types |
| `runtime/cute/runtime.h` | `Fn`, `alive`, `Nullable<Fn>`, `str` refusal |

## Depends on

- The run-time check work (`cute::Checked`, `cute::Weak`, `cute::Watch`, commit
  `318c8b5` in the worktree branch) being merged. C2 onward uses it.
- The module design: a function type in an exported signature needs nothing
  special, `@stored` is part of the signature.
- The object-list design: a `[fn()]` field holds no objects, so it needs no rule
  from that work.

## Risks

- Two closure kinds is one more thing to learn. The error messages above must
  name the fix.
- A callback that outlives its `self` stops the program. It does not silently do
  nothing. A program that wants silence writes `weak` and `if let`.
- A method that returns a closure over `self` does not keep the instance alive:
  `Repo().loader()` fails at its first call. `Repo().load` as a method value
  does keep it, because the instance is captured from outside. This difference
  must be in `SYNTAX.md`.
- AddressSanitizer did not report a use after free of a `QString` whose only
  reader is inside libQt. Lifetime tests in `tests/run` should capture ints or
  `std` data, or check the run-time message.

## What was measured

Hand-written C++ in this directory, built with g++ 15.2 and clang 21.1 with
`-fsanitize=address,undefined` (`./run.sh <file> <name> [-DNAIVE]`):

| File | With the design | Naive version |
|------|-----------------|---------------|
| `c1_capture.cpp` | `cute: used a borrowed object that was already deleted` | `heap-use-after-free` |
| `c2_selfreset.cpp` | prints, then `cleared` | plain `std::function`: `heap-use-after-free` |
| `c3_cycle.cpp` | `live nodes: 0` | `-DSTRONG`: `live nodes: 1`, `136 byte(s) leaked` |
| `c4_async.cpp` | prints the captured text | coroutine lambda: `heap-use-after-free` |
| `c5_containers.cpp` | `QList` and `QHash` of `cute::Fn` work; missing key reads null | |

`c4_async.cpp` uses a small hand-written coroutine type, not QCoro.

## Steps

Each step is one or a few commits with its test in `tests/run`, `tests/fail` or
`tests/emit`.

### C0. Stop connections from copying a local closure that captures

Depends on: nothing.

```cute
object N: QObject { prop v: Int = 0 }
fn hook(n: N) {
    var total = 41
    let add = |x: Int| x + total
    on n.vChanged { print("{add(1)}") }
}
fn main() {
    let n = N()
    hook(n)
    n.v = 1
}
```

Expected: `error: closure `add` refers to the variables around it and cannot be
used in a connection`. With `let add = |x: Int| x + 1` it still prints `2`.

### C1. Parse and print function types

Depends on: nothing. Test: a parse golden with every form in "Syntax";
`cutec fmt` leaves it unchanged; `fn f(x: fn(Int)??)` reports `a type can be
nullable only once`.

### C2. Function-typed parameters, local kind

Depends on: C1, merged run-time checks.

```cute
fn twice(f: fn(Int) -> Int, x: Int) -> Int { f(f(x)) }
fn square(x: Int) -> Int { x * x }
fn main() {
    var calls = 0
    print("{twice(|x| { calls += 1; x + 1 }, 1)} {calls} {twice(square, 3)}")
}
```

Expected output: `3 2 81`.

### C3. Stored closures: typed `let`, return, list, map

Depends on: C2.

```cute
fn adder(n: Int) -> fn(Int) -> Int { |x| x + n }
fn main() {
    let steps: [fn(Int) -> Int] = [adder(1), adder(10)]
    var v = 0
    for s in steps { v = s(v) }
    var n = 1
    let k = n
    let get: fn() -> Int = || k
    n = 2
    print("{v} {get()} {n}")
}
```

Expected output: `11 1 2`. Fail cases: capture of a `var`; returning a local
closure.

### C4. Fields, `@stored`, nullable, object captures

Depends on: C3.

```cute
object Win: QObject { prop title: String = "main" }
object Button: QObject {
    var onClick: (fn())? = null
    fn setClick(@stored f: fn()) { onClick = f }
    fn click() {
        if let f = onClick {
            onClick = null
            f()
        }
    }
}
fn wire(b: Button, w: Win) { b.setClick(|| print(w.title)) }
fn main() {
    let b = Button()
    var w: owned Win? = Win()
    wire(b, w!)
    b.click()
    b.click()
    wire(b, w!)
    w = null
    b.click()
}
```

Expected output: `main`, then on stderr
`cute: used a borrowed object that was already deleted`, exit by abort.
Fail case: `setClick` without `@stored` reports the message in the table.

### C5. `self`, method values, `weak` classes, cycle errors

Depends on: C4.

```cute
class Counter {
    var n: Int = 0
    var bump: (fn())? = null
    fn arm() { bump = || n += 1 }
}
fn main() {
    let c = Counter()
    c.arm()
    c.bump!()
    c.bump!()
    let w: weak Counter? = c
    let read: fn() -> Int = || w?.n ?? -1
    print("{read()}")
}
```

Expected output: `2`, and a `CUTE_SANITIZE` run reports no leak. Fail case:
`c.bump = || c.n += 1` reports the cycle message.

### C6. `Result` and `async` closures

Depends on: C4.

```cute
class Loader { var f: (async fn(String) -> Int)? = null }
async fn main() {
    let l = Loader()
    let tag = "tag"
    l.f = |s| {
        await sleep(1)
        s.size() + tag.size()
    }
    let task = l.f!("abcd")
    l.f = null
    print("{await task}")
}
```

Expected output: `7`, clean under AddressSanitizer.

### C7. `connect` with a function value

Depends on: C4. Program: an `object` with `prop v`, `n.vChanged.connect(f)`
where `f: fn()` prints `changed`. Setting `v` once prints `changed`; after
`link.disconnect()` a second change prints nothing.

### C8. Live-instance report in `--checked` (optional)

Depends on: C5. Program: two classes that hold each other. Expected stderr at
exit: `cute: still alive: A (1), B (1)`.
