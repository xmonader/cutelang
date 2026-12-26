# Collections of objects in Cute: owned, child, weak and borrowed

Design only. Based on commit 8339cd7 (run-time checks for non-QObjects are in:
`cute::Checked`, `cute::Weak`, `cute::Tracked`, `cute::Watch`). The C++ in this
document was written by hand and run; the sources are next to this file.

## 1. The problem

* A field can be `owned T`, `child T` or `weak T?`, but `[owned T]` is rejected
  ("a field cannot keep borrowed or owned objects in a container; use `weak`
  elements"). People wrap each object in a `class` to get a list of owned ones.
* A custom `QLayout` cannot be written: it must own its `QLayoutItem`s, and
  `override fn addItem(item: owned QLayoutItem)` is rejected too ("`addItem`
  must take (QLayoutItem?)").
* A list, set, map or generic class holds plain pointers. A program that today's
  `cutec` accepts reads freed memory (measured, section 9, `gen_hole`).

`[weak T?]` already works today, also in fields, and lowers to
`QList<QPointer<T>>`. It stays valid.

## 2. Syntax

| Written | Meaning | Where | C++ |
|---|---|---|---|
| `[T]` | borrowed objects, checked | locals, parameters, returns | `QList<cute::Checked<T>>` |
| `[T?]`, `[weak T?]` | weak; a dead element reads `null` | anywhere (a field must say `weak`) | `QList<cute::Weak<T>>` |
| `[owned T]` | the list is the only owner | locals, fields of `object` and `class`, parameters, returns | `cute::OwnedList<T>` |
| `[child T]` | the elements have `self` as Qt parent | fields of `object` only | `QList<cute::Checked<T>>` |
| `[K: T]` | borrowed values | as `[T]` | `QHash<K, cute::Checked<T>>` |
| `[K: weak T?]` | weak values | as `[weak T?]` | `QHash<K, cute::Weak<T>>` |
| `[K: owned T]` | owned values | as `[owned T]` | `cute::OwnedMap<K, T>` |
| `[K: child T]` | child values | as `[child T]` | `QHash<K, cute::Checked<T>>` |
| `Set<T>` | borrowed, by identity | locals, parameters, returns | `QSet<cute::Checked<T>>` |

The parser already accepts `owned`, `child` and `weak` inside `[...]`.

```cute
object Panel: QWidget {
    var rows: [owned Row] = []            // deleted with the panel
    child var labels: [QLabel] = []       // Qt parent is the panel
    var selected: [weak Row?] = []        // does not keep anything alive
    var byName: [String: owned Row] = []

    fn add(name: String) {
        rows.append(Row(name))            // a new object moves into the list
        labels.append(QLabel(name, parent: self))
    }
    fn drop(i: Int) { rows.removeAt(i) }  // deletes the row
    fn move(i: Int, other: Panel) { other.rows.append(rows.takeAt(i)) }
}
```

`owned T` elements may be any object type. `child` and `weak` need a QObject, as
today.

**Borrowed lists are not allowed in fields.** A field outlives the call, and a
single borrowed object is not allowed there either ("object-typed field needs
`owned`, `child` or `weak`"). The run-time check turns a mistake into a stop
instead of memory corruption; it does not make the program right. A field that
refers to somebody else's objects uses `[weak T?]`.

## 3. Semantics

### 3.1 Weak elements

An element whose object is deleted becomes `null` and stays in place. `size()`,
indexes and the positions seen by a running loop do not change. `xs[i]` and the
variable of `for x in xs` have type `T?`.

```cute
for w in watchers {
    if let live = w { live.ping() }
}
watchers.removeAll(null)        // drops the dead ones, when the program wants to
let live: [Watcher] = watchers.live()     // new method: the non-null ones
```

`contains`, `indexOf` and `removeOne` compare identity. A `Set<weak T?>` and a
weak map key are rejected: the hash would have to change when the object dies.

### 3.2 Dead elements in borrowed, owned and child lists

The element type is not nullable, but somebody else can still delete the object
(Qt, a parent, `deleteLater`, another owner).

* `xs[i]`, `map`, `filter`, `sorted` and passing the list to Qt stop with "used a
  borrowed object that was already deleted" when they touch it.
* `for x in xs` skips elements that are gone when their turn comes.
* `size()`, `removeAt`, `clear`, `contains` and `==` never stop. A dead element
  is not equal to any live object.

Skipping in `for` is what makes "a handler removes a sibling while I broadcast
to all rows" work (owner decision 3).

### 3.3 Operations

`x` is a borrowed `T`, `o` an `owned T`.

| Operation | `[owned T]` | `[child T]` | `[T]`, `[weak T?]` |
|---|---|---|---|
| `append(o)`, `prepend`, `insert(i, o)` | moves `o` in | `o` made with `parent: self` | stores a reference |
| `xs[i]` | borrowed `T` | borrowed `T` | `T` or `T?` |
| `xs.value(i)` (new) | `T?`, null outside the list | same | same |
| `xs[i] = o` | deletes the old element | forgets the old one | replaces |
| `replace(i, o)` (new) | returns the old one as `owned T` | returns `T` | returns `T` |
| `takeAt(i)`, `takeFirst()`, `takeLast()` | `owned T`, `owned T?` | `T`, `T?` | `T`, `T?` |
| `removeAt(i)`, `removeOne(x)`, `clear()` | deletes | forgets; Qt still owns the child | forgets |
| `removeLater(i)` (new) | releases and calls `deleteLater()` | calls `deleteLater()`, forgets | not available |
| `takeAll()` (new) | `[owned T]`, list is empty after | not available | not available |
| `move(from, to)`, `swapItemsAt` | reorders | reorders | reorders |
| `sort(\|a, b\|)` (new, in place) | yes | yes | yes |
| `map`, `filter`, `sorted` | return new lists, never change this one | same | same |

* Moving between lists is `b.append(a.takeAt(i))`. There is no form that leaves
  the element in both.
* `filter` and `sorted` of an owned list return a borrowed `[T]`. `map` returns
  `[R]`; when the closure returns a new or `owned` object it returns `[owned R]`
  (today "a list cannot own objects; give them a parent").
* An `[owned T]` value converts to `[T]` (a read-only snapshot) wherever `[T]` is
  expected. The conversion is O(1), see section 4.
* A borrowed map `[K: owned T]` offers `m[k] -> T?`, `insert`, `m[k] = o`
  (deletes the old value), `remove(k)` (deletes), `take(k) -> owned T?`,
  `keys()`, `values() -> [T]`, `clear()`, `contains`, `size`.

### 3.4 `for` while the list changes

`for` runs over the list as it was when the loop started, as it does today for
every container. Elements appended during the loop are not visited. Elements
removed but still alive are visited. Elements deleted during the loop are
skipped (weak lists yield `null` instead).

### 3.5 `list[i]` and the borrow rules

`xs[i]` is a borrowed reference whose owner is the list (the local, or the field).

* It cannot be returned or stored in an outer scope beyond the list ("`y` would
  refer to `xs`, which is deleted at the end of its scope"). No new rule.
* For every object type it is checked at run time, so `takeAt`, `removeAt` and
  `clear` on the list are not compile errors. The one exception is the existing
  one: types that DESIGN.md lists as unchecked (a QObject held as a non-QObject
  base, such as `QLayoutItem`). For these, any use of the reference after a
  removing call on the list is an error: "`item` refers to an element of `items`,
  which `takeAt` may have removed".
* Assigning a whole owned list, or moving it, ends all references into it (the
  existing "has been replaced or moved" error).

### 3.6 Ownership rules and error messages

| Code | Message |
|---|---|
| `ys.append(x)` into `[owned T]`, `x` borrowed | ``` `ys` owns its elements, and `x` belongs to somebody else ``` |
| `b.append(a[0])` | ``` `b` owns its elements; use `a.takeAt(..)` to move this one out of `a` ``` |
| `xs.append(n)` twice with one local `n` | ``` `n` was already given to `xs` ``` (also "may have been given" after a branch) |
| `item.setOwner(xs[0])` or a `@transfer` argument, non-QObject element | ``` `xs` still owns this element; use `xs.takeAt(..)` to give it away ``` |
| `var ys: [owned T] = obj.rows` | ``` `rows` owns its objects and cannot be copied; move them with `takeAll()` ``` |
| owned list in a `struct` | existing: ``` a `struct` is copied, so it cannot own an object; use a `class` ``` |
| owned or borrowed list in an enum payload | existing: ``` an enum payload cannot hold a borrowed or owned object; use `weak` ``` |
| borrowed list in a field | ``` a field cannot keep borrowed objects; use `owned`, `child` or `weak` elements ``` |
| `[[owned T]]`, `[[child T]]` | ``` a list cannot hold a list that owns objects; put it in a `class` ``` |
| `Box<owned N>`, `Box<[owned N]>` | ``` a type argument cannot own objects ``` |
| `Set<owned T>`, `Set<weak T?>` | ``` a set cannot own or weakly hold objects; use a list ``` |
| `[child T]` given an object without `parent: self` | existing: ``` a `child` field can only hold an object created with `parent: self` ``` |
| a borrowed list to a `@transfer` list parameter, non-QObject elements | ``` `appendRow` takes ownership; pass an `[owned T]` list or new objects ``` |

A local list variable given to an `[owned T]` local, parameter or field moves
(`let b: [owned T] = a`). `let b = a` without a type borrows, as for `owned T`.
An object appended from a local `o` leaves `o` usable as a borrowed reference,
like today's `@transfer` rule.

### 3.7 Nesting, containers, generic classes

* `[Row]` where `Row` is a `class` that has an owned list: fine (`shared_ptr`).
* `Result<[owned T], E>`: allowed, move-only, handled like `Result<owned T, E>`.
* `[owned T]?`: rejected in version 1; an empty list says the same.
* `struct` fields may be `[weak T?]` only (copyable).
* Generic classes get the checked type as their argument: `Box<N>` is
  `Box<cute::Checked<N>>`, `Box<N?>` is `Box<cute::Weak<N>>`. Inside the template
  `T?` is `cute::nullable<T>`, which maps `Checked<N>` to `Weak<N>`. A generic
  class that *owns* objects (`var items: [owned T]`) needs a bound saying "T is
  an object". That depends on the closures, generics and interfaces design.

### 3.8 Qt methods that take or return lists

* `children()` is `[QObject]`: a borrowed, checked snapshot
  (`cute::refs(obj->children())`). Deleting a sibling inside `for c in
  obj.children()` is safe (today it is not).
* Every Qt result of type `QList<T*>` is wrapped the same way. Objects that Qt
  created and that are not QObjects have no token and stay unchecked (existing
  hole, shown in `t6_items`).
* A Qt parameter `QList<T*>` gets `cute::raw(list)`, which checks every element.
* A `@transfer` list parameter given an owned list variable or a `takeAll()`
  releases every element. A borrowed use of the variable stays valid, as today.
* Qt methods whose list result belongs to the caller (`QStandardItem.takeRow`,
  `takeColumn`, `QTreeWidgetItem.takeChildren`) get an `@owned` override and
  return `[owned T]`. Today they leak.

### 3.9 Destruction order and re-entrancy

* Removing operations update the list first and delete last. A `deinit` or a
  `destroyed` handler therefore sees a list without the dying element and may
  change, clear or refill it.
* `clear()` empties the list, then deletes last to first. What a `deinit` appends
  meanwhile stays.
* A dying list deletes last to first, like locals, and repeats until empty.
* An `object` with owned lists gets a destructor that runs `deinit`,
  disconnects `cute_links`, then clears the lists in reverse declaration order,
  all before any field or base is destroyed. So no handler of the owner runs
  during the deletions, and an element that reaches back through a weak
  reference finds a whole object.
* A `deinit` that deletes the object holding the list is safe: no list member is
  touched after a delete (tested).
* `sort` stops with "a list changed while it was being sorted" if the comparator
  changes it.
* Not solved: an element that removes itself from its owning list inside its own
  method or handler is deleted while it runs. That is the existing hole "an
  object that a signal handler deletes while one of its own methods runs", which
  owned lists make easier to hit. `removeLater` is the answer for that case, and
  the docs must say so.

### 3.10 QML

* `[owned T]` and `[child T]` cannot be a `prop` (as `owned` today). Expose a
  method: `@invokable fn rows() -> [Row]` returns `QList<Row*>` and calls
  `cute::keep` on every element, so QML does not collect them.
* `@invokable fn takeAll() -> [owned Row]` calls `cute::give` on every element.
* A `[T]` parameter that QML passes is checked for `null` elements, stopping with
  the method, parameter and line, as for single objects.
* A `prop` of `[weak T?]` in a QML-reachable object stays rejected like other
  lists of nullable values, unless `qml.rs` adds a `QList<T*>` view.
* Whether QML takes ownership of parentless objects inside a returned list is not
  verified here. Step 12 tests it.

## 4. Generated C++

The boundary rule: Cute-to-Cute code (locals, fields, function and method
signatures, signals) uses the checked types. `QList<T*>` appears only where
someone else fixes the signature: `extern` calls, `override fn`, and the
properties, signals, slots and invokables of QML-reachable objects.

Signals with checked list types work with moc, direct and queued, and a queued
handler sees a deleted element as dead instead of dangling (`t7`).

```cpp
// var rows: [owned Row] = []; child var labels: [QLabel] = []; var selected: [weak Row?] = []
cute::OwnedList<Row> rows;
QList<cute::Checked<QLabel>> labels;
QList<cute::Weak<Row>> selected;

rows.append(cute::own(new Row(name)));                    // rows.append(Row(name))
other->rows.append(rows.takeAt(i));
const auto cute_t1 = rows.view();                         // for r in rows
for (const cute::Checked<Row> &r : cute_t1) {
    if (!r.alive()) continue;
    r->refresh();
}
Panel::~Panel() { /* deinit */ cute_links.clear(); rows.clear(); }
```

`cute::OwnedList<T>` keeps two parallel containers: `std::vector<cute::Owned<T>>`
for ownership and `QList<cute::Checked<T>>` as the borrowed view. `QList` needs
copyable elements and `Owned` is move-only, so the owners cannot live in the
`QList`. The view makes `for`, `[T]` conversion and `map` cost one reference
count increment. The full class is in `inc/cute/collections.h`; the removal path
is:

```cpp
[[nodiscard]] Owned<T> takeAt(qint64 i) {
    check_index(i, size());
    Owned<T> out = std::move(slots_[i]);
    slots_.erase(slots_.begin() + i);   // shifts only, deletes nothing
    view_.removeAt(i);
    return out;
}
void removeAt(qint64 i) { Owned<T> gone = takeAt(i); }   // deleted at the closing brace
```

The layout case, in Cute and as generated (full program `t5_flow.cpp`):

```cute
object FlowLayout: QLayout {
    var items: [owned QLayoutItem] = []
    override fn addItem(item: owned QLayoutItem) { items.append(item); invalidate() }
    override fn count() -> Int32 { items.size() }
    override fn itemAt(index: Int32) -> QLayoutItem? { items.value(index) }
    override fn takeAt(index: Int32) -> owned QLayoutItem? {
        if index < 0 || index >= items.size() { return null }
        items.takeAt(index)
    }
}
```

```cpp
void addItem(QLayoutItem *item) override { items.append(cute::own<QLayoutItem>(item)); invalidate(); }
QLayoutItem *itemAt(int index) const override { return items.value(index); }
QLayoutItem *takeAt(int index) override {
    if (index < 0 || index >= items.size()) return nullptr;
    cute::Owned<QLayoutItem> taken = items.takeAt(index);
    invalidate();
    return taken.release();
}
```

New rule needed: an `override fn` parameter that the bindings mark `@transfer`
may be declared `owned T`. The C++ signature stays `T*` and the body wraps it.

## 5. Rejected alternatives

| Alternative | Why not |
|---|---|
| Borrowed `[T]` fields, relying on run-time checks | Turns a lifetime mistake into a stop in production, far from its cause. Single fields do not allow it. |
| Weak elements vanish from the list | Any call that deletes an object would shift indexes. `for i in 0..xs.size()` could then go out of range. Needs a `destroyed` connection per element and does not work for non-QObjects. |
| Owned elements vanish when somebody else deletes them | Same index shifting, same per-element connection. |
| `for` stops at a dead element | Breaks "remove while broadcasting" for owned lists. Kept as owner decision 3. |
| `QList<T*>` plus compile-time prediction for borrowed lists | This is today's design; it reads freed memory (section 9). |
| `QList<std::shared_ptr<...>>` as the owned list | Two owners per object: a taken element stays alive while a loop holds it, so `deinit` runs at an unpredictable time, and it costs an allocation per element. |
| Deferred deletion while a loop runs | `deinit` output order would depend on enclosing loops. More state, more cases. |
| `std::vector<cute::Owned<T>>` alone | Re-entrant removal from a `deinit` deleted three objects for two removals and then failed (`t2_naive`). |
| `for` over an owned list iterating the live list | A change during the loop would need an abort or index games; lists elsewhere iterate a snapshot. |
| Nested `[[owned T]]` | Needs a second owning container shape in every operation. A `class` around the inner list does it. |
| Raw `QList<T*>` in signals, wrapped by the handler | An earlier handler can delete an element before the next one wraps it: undefined behaviour. |

## 6. Cost

1,000,000 QObjects, `-O2`, median of 9 runs, two runs per compiler. The machine
had load average 24 on 22 CPUs, so treat differences under 30% as noise.

| Operation | g++ 15.2 | clang++ 21.1 |
|---|---|---|
| iterate `QList<T*>`, sum a field | 6.4, 11.5 ms | 8.1, 6.6 ms |
| iterate checked list by `const &` with `alive()` | 10.4, 14.0 ms | 12.1, 11.8 ms |
| iterate checked list, copy per element | 16.6, 20.9 ms | 17.3, 23.6 ms |
| wrap a `QList<T*>` from Qt (first time / later) | 53/40, 82/48 ms | 67/46, 56/62 ms |
| `cute::raw` for a Qt call | 6.1, 7.8 ms | 9.5, 5.8 ms |
| first change while a loop holds the list (detach) | 31.7, 36.7 ms | 42.3, 35.5 ms |

Bytes per element: `T*` 8, `Checked<T>` 48, owned element (`Owned` 72 plus view
48) 120.

So: emit `const cute::Checked<T> &` in `for` (safe, the snapshot is `const`),
about 4 to 6 ms more per million than plain pointers. Copying per element, which
`for_stmt` emits today for guarded types, costs about 10 ms more. A compact
`Watch` (a `variant` of `QPointer` and `Token`) would cut 48 bytes to about 32;
not measured, not needed for version 1.

## 7. Compiler and runtime changes by file

* `runtime/cute/runtime.h`: `Checked` gets a default constructor, a constructor
  from `Weak`, identity `==` (with `Checked`, `T*`, `nullptr`), `qHash`,
  `alive()`; `Weak` gets a constructor from a `Checked` that does not stop when
  it is dead; `Nullable<Checked<T>>` is `Weak<T>` with matching `held` and
  `unwrap`; `refs`, `raw`; `at`, `lookup`, `first`, `take_at` work on the new
  element types. `Links::clear()`.
* `runtime/cute/collections.h` (new): `OwnedList`, `OwnedMap`.
* `runtime/cute/qml.h`: `keep` and `give` over lists, null check of list
  parameters.
* `ast.rs`, `parser.rs`: nothing for types. `fmt.rs`: check that it prints the
  element kind.
* `types.rs`: `List(Owned(..))`, `Map(_, Owned(..))` count as unique;
  `holds_object`, `borrows`, `holds_generic` look at element kinds (an owned list
  is not a borrow).
* `symbols.rs`: field rules (element `owned`, `child`, `weak`; `ref_kind` of a
  `child` list), `resolve` for the rejected shapes, `owns` and `find_owning`,
  `holds_owned` and `replacements` for the new method names (`takeAll`,
  `replace`, `removeLater`), `override` adaptation for `@transfer` parameters.
* `lower.rs`: `cpp`, `cpp_class` and `cpp_arg` (checked type arguments), `array`
  and `map` literals, `coerce` (owned list to `[T]`, `[]` to `OwnedList`),
  `collection_call` (give `cute::map` its result type explicitly, or the lambda's
  `T*` leaks into the list type), `method_call` and `keep_arguments` (moves into
  owned lists, the unchecked-type invalidation, `removeOne` counts as an effect
  so operands stay ordered), `for_stmt`, `index`, `assign`, `place_args` (wrap
  and unwrap at `extern` calls).
* `borrow.rs`: a "given away" flag joined with OR across paths, so a second
  `append` of one object is an error. Today `kept` is joined with AND.
* `emit.rs`: destructor that clears owned lists, `override` with `owned`
  parameter, `QList<T*>` at QML and override boundaries, includes.
* `qml.rs`: which list types the interface accepts.
* `bindings/qt6/Cute.qapi`: `value`, `replace`, `takeAll`, `removeLater`, `move`,
  `sort`, `removeIf`, `live`. `overrides/QtGui.txt`, `QtWidgets.txt`: `@owned`
  list results.
* `docs/DESIGN.md`, `docs/SYNTAX.md`.

Dependencies on the other designs: closure types for `sort`, `removeIf`, `map`
(their parameters are borrowed elements); generic bounds for owning generic
classes; generic functions must use the same checked type arguments; modules must
export signatures with the checked element types; tests that expect a stop use
the existing `exitcode` and `expected.err` files.

## 8. Risks

1. Behaviour changes for existing programs: a borrowed list or generic class that
   touched a deleted object now stops (it was undefined before). `==` between two
   references no longer stops on a dead one. Three existing run tests with their
   types switched by hand print the same output (section 9); the whole suite must
   be run after step 2.
2. `@owned` on `takeRow`, `takeChildren` changes the result type. A program that
   keeps such items in an outer scope would now get a compile error, or the items
   deleted. Check `tests/` and `examples/` before adding the override.
3. Objects without a token (made by Qt, factories) look alive. A list does not
   change that.
4. `QLayoutItem` elements that Qt deletes after `takeAt` leave their entry in the
   token registry until that memory is recorded again, and references to them
   are not told. Inferred from `Registry` and `Owned::release`, not measured.
5. `Weak::data()` and `value(i)` on a non-QObject: build the `Weak` from the
   stored watch, not from the raw pointer, or every `itemAt` takes the registry
   lock.
6. `QList<cute::Checked<T>>` in a header needs what `Checked<T>` needs of `T`.
   Forward-declared element types (a list of a type defined later) need a test in
   step 5; not tried.
7. A list of QObjects used from another thread has the same limits as `QPointer`.

## 9. What was run

In the directory of this file. ASan and UBSan, g++ 15.2 and clang++ 21.1,
`-Wall -Wextra -Werror` (not for the benchmark). `build.sh name` and `gen.sh dir`
rebuild.

| Program | What it shows |
|---|---|
| `gen_hole` | C++ from today's `cutec`, list and generic class: `heap-use-after-free` under both compilers |
| `gen_hole_fixed` | the same with `QList<cute::Checked<N>>`, `Keep<cute::Checked<N>>`: "used a borrowed object that was already deleted" |
| `compat_borrows`, `_generics`, `_classes` | existing run tests with element and type arguments switched: output equals `expected.txt` |
| `t1_owned` | take, move between lists, replace, sort, snapshot loop, external delete, `Tracked` items |
| `t2_reentry` | `deinit` and `destroyed` change the list; `deinit` deletes the owner: clean |
| `t2_naive` | the plain vector version deletes objects that were not removed |
| `t3_weak` | objects die during iteration: null in place; identity, `QSet` lookup of a dead ref |
| `t4_map` | replace, take, re-entrant `remove` and `clear` |
| `t5_flow` | flow layout: wrapping, Qt's own `takeAt` on widget deletion, `removeWidget`, all items freed |
| `t6_items` | an item Cute made is noticed when Qt deletes it; one Qt made is not |
| `t7` | checked list type as a signal argument, direct and queued |

These are hand-written imitations. No `cutec` change exists, so nothing here
tests the checker.

## 10. Owner decisions

1. Weak elements become `null` (recommended) or vanish from the list.
2. Borrowed `[T]` fields stay forbidden (recommended) or are allowed because
   references are checked.
3. `for` over a list of non-null objects skips deleted ones (recommended) or
   stops with the usual message.

## 11. Implementation steps

Each test is a new directory in `tests/run` or a file in `tests/fail`. Unless
stated, programs start with this class, called `PRE` below:

```cute
object N: QObject {
    let name: String
    init(name: String, @parent parent: QObject? = null) { self.name = name }
    deinit { print("free {name}") }
}
fn names(xs: [N]) -> String { xs.map(|x| x.name).join(" ") }
```

Every step also requires `make verify` to stay green.

### Step 1. Runtime element types (depends on nothing)

`Checked` additions, `Nullable<Checked>`, `refs`, `raw`, `collections.h`.
Acceptance: a C++ test made from `t1_owned.cpp`, `t2_reentry.cpp`, `t3_weak.cpp`
and `t4_map.cpp`, run under ASan and UBSan with both compilers. Expected output
is what section 9 describes; no sanitizer report.

### Step 2. Borrowed containers are checked (depends on 1)

`[T]`, `[K: T]`, `Set<T>` of objects, `for`, `map`, `filter`, Qt boundary
wrapping including `children()`.

```cute
object N: QObject { prop v: Int = 3 }
object App: QObject {
    owned var n: N? = null
    signal drop()
    on drop { n = null }
}
fn main() {
    let app = App()
    app.n = N()
    var xs: [N] = []
    xs.append(app.n!)
    app.drop()
    print("list {xs[0].v}")
}
```

Expected: no output; stderr `cute: used a borrowed object that was already
deleted`; nonzero exit.

### Step 3. Generic classes are checked (depends on 2)

```cute
object N: QObject { prop v: Int = 3 }
object App: QObject {
    owned var n: N? = null
    signal drop()
    on drop { n = null }
}
class Keep<T> {
    var x: T
    init(x: T) { self.x = x }
}
fn main() {
    let app = App()
    app.n = N()
    let keep = Keep(x: app.n!)
    print("{keep.x.v}")
    app.drop()
    print("{keep.x.v}")
}
```

Expected stdout `3`, then the same message on stderr and a nonzero exit.
`tests/run/generics`, `borrows`, `classes` unchanged.

### Step 4. Weak lists on `cute::Weak` (depends on 2)

`for` yields `T?`, `removeAll(null)`, `live()`.

```cute
// PRE
fn main() {
    var w: [weak N?] = []
    let a = N("a")
    w.append(a)
    if true {
        let b = N("b")
        w.append(b)
    }
    for x in w { print(x?.name ?? "-") }
    print("{w.size()} {names(w.live())}")
    w.removeAll(null)
    print("{w.size()}")
}
```

Expected:

```
free b
a
-
2 a
1
free a
```

### Step 5. `[owned T]`: declare, fill, read, destroy (depends on 1, 2)

Locals and fields, literals, `append`, `insert`, `[]`, `value`, `size`, `for`,
conversion to `[T]`, destructor. Static errors for borrowed appends and double
appends.

```cute
// PRE
object Hub: QObject {
    var rows: [owned N] = []
    deinit { print("hub goes") }
    fn add(name: String) { rows.append(N(name)) }
}
fn main() {
    if true {
        let h = Hub()
        h.add("a")
        h.add("b")
        let n = N("c")
        h.rows.append(n)
        print("{names(h.rows)} / {n.name} {h.rows.value(9) == null}")
        for r in h.rows { print(r.name) }
    }
    print("end")
}
```

Expected:

```
a b c / c true
a
b
c
hub goes
free c
free b
free a
end
```

Fail test:

```cute
// PRE
fn main() {
    var xs: [owned N] = []
    let n = N("a")
    xs.append(n)
    xs.append(n)   // error: `n` was already given to `xs`
}
```

### Step 6. Taking, removing, replacing, moving (depends on 5)

`takeAt`, `takeFirst`, `takeLast`, `takeAll`, `removeAt`, `removeOne`, `clear`,
`xs[i] = o`, `replace`, `move`, `swapItemsAt`, `removeLater`.

```cute
// PRE
fn main() {
    var a: [owned N] = [N("x"), N("y"), N("z")]
    var b: [owned N] = []
    b.append(a.takeAt(1))
    print("{names(a)} | {names(b)}")
    a[0] = N("w")
    print(names(a))
    for n in a {
        print("visit {n.name}")
        if a.size() == 2 { a.removeAt(1) }
    }
    a.clear()
    print("{a.size()} {b.size()}")
}
```

Expected:

```
x z | y
free x
w z
visit w
free z
free w
0 1
free y
```

(`free w` comes from `clear()`; `z` is skipped by the loop.)

Fail test:

```cute
// PRE
fn main() {
    var a: [owned N] = [N("x")]
    var b: [owned N] = []
    b.append(a[0])   // error: `b` owns its elements; use `a.takeAt(..)`
}
```

### Step 7. Sorting, mapping, passing and returning (depends on 6)

`sort`, `filter`, `sorted`, `map` to `[owned R]`, `[owned T]` parameters,
returns and `Result`.

```cute
// PRE
fn build() -> [owned N] { ["b", "c", "a"].map(|s| N(s)) }
fn main() {
    var xs = build()
    let view = xs.filter(|n| n.name != "c")
    xs.sort(|l, r| l.name < r.name)
    print("{names(xs)} / {names(view)}")
}
```

Expected:

```
a b c / b a
free c
free b
free a
```

Fail test:

```cute
// PRE
fn main() {
    var keep: [N] = []
    if true {
        var xs: [owned N] = [N("a")]
        keep = xs   // error: would refer to `xs`
    }
}
```

### Step 8. Owned parameters in overrides, and the flow layout (depends on 6)

Acceptance: `examples/12-flow-layout`, the `FlowLayout` of section 4 plus
`sizeHint`, `minimumSize`, `setGeometry`, driven offscreen with four 60x20
buttons, spacing 4, zero margins, width 140.

```
4: 0,0 64,0 0,24 64,24
after delete 3: 64,0 0,24
```

The second line comes after deleting the second button and lists the positions
of the third and fourth. Both lines were measured with the hand-written C++.
Runs under ASan with both compilers without a report.

### Step 9. `[child T]` (depends on 5)

```cute
// PRE
object Hub: QObject {
    child var kids: [N] = []
    fn add(name: String) { kids.append(N(name, parent: self)) }
}
fn main() {
    if true {
        let h = Hub()
        h.add("a")
        h.add("b")
        h.kids.removeAt(0)
        print("{h.kids.size()} {h.children().size()}")
    }
    print("end")
}
```

Expected:

```
1 2
free a
free b
end
```

Qt deletes children in creation order. Fail test: `kids.append(N("x"))` gives
the existing `child` message.

### Step 10. Owned and child maps (depends on 6)

```cute
// PRE
fn main() {
    var m: [String: owned N] = [:]
    m.insert("a", N("a1"))
    m["a"] = N("a2")
    print(m["a"]?.name ?? "-")
    let t = m.take("a")
    print("{t!.name} {m.size()} {m["a"]?.name ?? "-"}")
}
```

Expected:

```
free a1
a2
a2 0 -
free a2
```

### Step 11. Qt calls that take or give ownership (depends on 7)

`@transfer` lists with `takeAll()`, `@owned` on `takeRow`, `takeColumn`,
`takeChildren`, the borrowed-list error.

```cute
import Qt.Widgets
fn main(args: [String]) {
    let app = QApplication(args)
    let model = QStandardItemModel()
    var row: [owned QStandardItem] = [QStandardItem("a"), QStandardItem("b")]
    model.appendRow(row.takeAll())
    print("{row.size()} {model.rowCount()} {model.columnCount()}")
    let back = model.takeRow(0)
    print("{back.size()} {back[1].text()} {model.rowCount()}")
}
```

Expected:

```
0 1 2
2 b 0
```

ASan with leak detection reports no leaked `QStandardItem`.

### Step 12. QML (depends on 7)

`@invokable fn rows() -> [Row]` on an owned list; a QML test reads the list,
calls `gc()`, then calls a method that prints every row's name. Expected output:
all names, and no `free` line before the backend is destroyed. A second case
passes `[null]` from QML to a `[Row]` parameter and expects the stop message
with method, parameter and line.
