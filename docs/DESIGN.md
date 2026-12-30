# Cute: a Qt-native language that compiles to C++

Status: implemented, milestones M0 to M7 (2026-12-22). `PLAN.md` lists the check
behind each milestone.

## Goal

The idea taken from Vala is the delivery model only: a language built around
one toolkit's object system, compiled to that toolkit's native language, with
no runtime of its own. Cute's syntax and semantics are designed from Qt's
concepts, not from Vala or C#. No compatibility with Vala is intended.

Qt's core concepts are objects with properties, signals and handlers, object
trees where the parent owns its children, and property bindings that
re-evaluate when their inputs change. Cute makes each of those a language
construct that the compiler checks, and lowers it to ordinary C++ with
`Q_OBJECT`, `Q_PROPERTY`, signals and `connect` calls.

What a user gets:

- `name.cute` compiles to `name.cute.h` and `name.cute.cpp`, which any Qt 6 CMake project builds.
  No runtime library beyond a small header-only support file.
- Full access to the Qt 6 API through generated binding files (`.qapi`).
- Declarative object trees and live property bindings in compiled code, the
  part of QML people like, with static types and no QML engine at runtime.
- Compile-time checks that Qt leaves to the programmer: null safety, QObject
  ownership, connections that outlive their receivers.

Non-goals for version 1: a new GUI toolkit, a garbage collector, running
without a C++ compiler, binding arbitrary non-Qt C++ libraries automatically.

## A taste of the language

```cute
import Qt.Widgets

object CounterWindow: QWidget {
    prop count: Int = 0
    signal reset()

    tree {
        QVBoxLayout {
            QLabel as label { text: "Count: {count}" }      // live binding
            QPushButton {
                text: "Increment"
                enabled: count < 10                          // live binding
                on clicked { count += 1 }
            }
            QPushButton {
                text: "Reset"
                on clicked { reset() }
            }
        }
    }

    on reset { count = 0 }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let win = CounterWindow()        // no parent, so its type is `owned CounterWindow`
    win.show()
    app.exec()
}
```

What each construct means:

- `object` declares a QObject subclass. `prop` declares a property; every
  property gets a notify signal (`countChanged`) without asking.
- `tree { ... }` builds child objects with `self` as the root. How a nested
  object attaches to its container comes from the bindings: a widget inside a
  widget gets it as parent, a widget inside a layout goes through
  `addWidget`, an action inside a menu goes through `addAction`.
- `as label` names a child, which makes it a field of type `child QLabel`.
- `prop: expression` inside a tree is a binding, not an assignment. The
  compiler finds every property the expression reads (here `count`), and
  re-evaluates it when any of their notify signals fire.
- `on clicked { ... }` is a handler. Its connection always uses the enclosing
  object as context, so Qt drops it when that object dies. That is the most
  common dangling-lambda bug in hand-written Qt code, and in Cute it cannot be
  written.

The shape of the header the compiler emits for the class (abridged; the real
output for a similar class is in `tests/emit/object.h`):

```cpp
class CounterWindow : public QWidget {
    Q_OBJECT
    Q_PROPERTY(int count READ count WRITE setCount NOTIFY countChanged)
public:
    explicit CounterWindow(QWidget* parent = nullptr);
    int count() const { return m_count; }
    void setCount(int v) { if (m_count == v) return; m_count = v; emit countChanged(); }
Q_SIGNALS:
    void countChanged();
    void reset();
private:
    int m_count = 0;
    QLabel* label = nullptr;
};
```

The constructor in the `.cpp` builds the tree. Each binding becomes a lambda
that is called once and connected to `countChanged` with `this` as context.

How bindings lower: Qt 6 has bindable properties (`QProperty`,
`Q_OBJECT_BINDABLE_PROPERTY`), but most widget properties, `QLabel::text`
included, are not bindable. So the compiler does the dependency tracking
itself, statically, from the properties an expression reads and their notify
signals. A binding that reads a property with no notify signal is a compile
error, because it could never update. A bound property cannot also be
assigned in code of the same object (compile error), so there is no question of
which one wins. Writes from C++ outside Cute are overwritten at the next
re-evaluation. A tree property whose value reads no property is assigned once,
before the `init` body runs, so `init` can change it.

## Mapping from Cute to C++

| Cute | C++ / Qt |
|------|----------|
| `object Foo: QObject` (or any QObject subclass) | `class Foo : public QObject { Q_OBJECT ... }`, heap-allocated |
| `class Foo` | reference-counted, `std::shared_ptr<Foo>`; may be generic |
| `struct Foo` | plain C++ value type, copyable |
| `prop x: T` | `Q_PROPERTY` + getter + setter with equality check + `xChanged` signal |
| `signal done(code: Int)` | declaration under `Q_SIGNALS:` |
| `on sig { ... }` / `on obj.sig(x) { ... }` | `QObject::connect(obj, &T::sig, self, lambda)` |
| `obj.sig.connect(f)` | same, for connections made at runtime; returns a `Connection` handle |
| `x: expr` inside `tree` | notify-driven binding (see above) |
| `fn f(a: Int) -> String` | member function, or free function in the namespace `cute_fn` |
| `enum E { A(String), B }`, `match` | `std::variant` of per-case structs, `std::visit`; `match` must be exhaustive |
| `let` / `var` | immutable / mutable local |
| `Int`, `Int32`, `Float`, `Bool`, `String` | `qint64`, `int`, `double`, `bool`, `QString` (literals lower to `u"..."_s`) |
| `[T]`, `[K: V]`, `Set<T>` | `QList<T>`, `QHash<K,V>`, `QSet<T>` |
| `T?`, `a?.b`, `a ?? b` | nullable types; non-null by default |
| `-> Result<T, E>`, `expr?` | `cute::Result<T, E>` with early return (see Errors) |
| `async fn` / `await` | C++20 coroutine (M6) |
| `Qt.AlignLeft | Qt.AlignTop` | `Qt::AlignLeft | Qt::AlignTop` (QFlags) |
| `"{count} items"` | `QStringLiteral("%1 items").arg(count)` |

Qt API names keep their C++ spelling (`addWidget`, `setText`), so every Qt
documentation page applies to Cute unchanged. For properties, Cute code uses
the property (`label.text = "x"`), not the setter.

### `const` in the generated C++

Cute has no `const` to write. The compiler decides it in two places.

A method of a `struct` is a `const` member unless it assigns to a field, calls
a method that changes a field (looked up on the field's own type, so
`text.isEmpty()` does not count and `text.append("x")` does), or calls a method
of its own that does. The same answer decides whether it can be called on a
`let`.

Methods of objects and classes are never `const`. An override has to repeat the
`const` of the Qt function (`data`, `rowCount`, `sizeHint`, `lessThan`), and its
body must still be able to do what any method does. The compiler emits

```cpp
QVariant data(const QModelIndex &index, int role) const override
{ return const_cast<Model *>(this)->cute_body_data(std::move(index), std::move(role)); }
QVariant cute_body_data(const QModelIndex &index, int role);
```

and writes the body into `cute_body_data`. The cast is defined behaviour here:
a Cute object is created with `new` and never declared `const`, so the pointer
being converted refers to a non-const object. It is what a C++ programmer does
with `mutable` for a cache. Deriving `const` through the call graph was the
other choice. It would have refused a `data` that fills a cache or emits a
signal, and it would have had to follow handlers, closures, interface methods
and generic classes to give an answer.

Qt's `const` no longer says that such a call changes nothing. Where a Cute type
of the module, or of one it uses, overrides a `const` method of Qt, a call of
that name is treated like a call of a Cute method, also through the Qt base
type: operands keep their order, and the caller checks that it still exists.
Not covered: an override written by an unknown importer of a library, and one
that Qt calls from inside another of its own methods (`index` calls `rowCount`).

### How generated code reads a value without copying it

Qt containers share their buffer between copies and copy it (detach) when a
non-const member is used while it is shared. Every parameter, field and second
name shares it, so a read through a non-const path copies the whole container.
The rule: generated code reads through `const` only.

- `cute::at` takes a `const` list. `cute::item` and `cute::entry` give something
  to change, and are emitted only for the place of an assignment, for the
  receiver of a method that changes it, and for a value whose address Qt takes.
  A change that used the reading form by mistake does not compile.
- A `const` method of a Qt value is called on `cute::read(x)`, because C++ picks
  the detaching overload of `first`, `data` or `find` for a non-const object.
- A value assigned out of a container is copied (`cute::value_of`) before the
  assignment changes the container.
- `+=` on a `String`, a list or a `QByteArray` appends to the target. The target
  is read before the value is computed, as with `x = x + y`: when computing the
  value runs code, `cute::append_to` appends in place only if that code left the
  target alone. `s = s + x` for a variable or field `s` is compiled as
  `s += x`. `x.p += y` on a `prop` of the program's own appends to what the
  object stores and emits the change signal (`cute_add_p`), except when `y` runs
  code, which could set `p`: then the old value is copied, `y` added and the
  setter called.

A method of a `struct` runs on a reference to the element, entry or field it is
called on, which is safe only while that storage stays. `deletes.rs` decides per
method name whether a body, or anything it calls, can change what is outside its
own struct: it deletes (see "A method that deletes the object it runs on"), or
writes to a field or list reached through a reference. Such a method, `const` or
not, is called on a copy when others can reach its receiver (`lower/places.rs`):
`cute::on_copy` puts the copy back into the same place, and a place that is gone
stops the program. An object on the way to the place is read once, so the copy
goes back into that object also when the method gave its name another one. A
function value that `sort`, `map` or a Qt method marked as calling it at once is
given, and was not written there as a closure, counts as code that may do
anything. A receiver that only the caller can reach, a local variable or
`self` of a struct, is left in place unless an argument is a closure or reads it.
An element read by `?.` is copied when the arguments run code.

The copy shares the struct's lists and texts until one of them changes, so such a
method that appends to a list of its own struct copies that list: the call takes
time in proportion to the struct, not to the container the struct is in. A call
on a struct, also inside a method, is matched with the method of that struct;
calls on anything else are matched by name. Measured with 1,000,000 calls on a list of 1,000,000 elements:
32 ms in place, 39 ms on a copy of a struct with one short list, 7 ms in place and
1.5 s on a copy when the calls go to 1,000 elements that each grow to 1,000.

Letting go of a value can run a `deinit`, which can change the container that is
letting go. Assignments to storage that others reach move the old value out first
(`cute::put`), and removing calls keep what they remove until they are done
(`cute::remove_at`, `cute::remove_held`, `cute::clear_held`), without a copy of
the container.

A `?.` call that changes its receiver emits one `if` for each step that can find
nothing and then changes the value in place, as `!` does.

Parameters stay values (`QList<T> xs`), not `const T &`. A copy of a Qt
container is a pointer and a reference count, and the function keeps what it was
given while the caller's variable or field changes, also across `await` and in a
job.

## Ownership model

GObject-style reference counting does not apply here: QObject is not
reference counted. Qt objects are owned by a parent, by a smart pointer, or by
nobody (leak). Cute makes the owner part of the type.

Reference kinds for QObject types:

| Written | Meaning | Lowers to | Allowed in |
|---------|---------|-----------|------------|
| `owned Foo` | sole owner, deletes on scope exit | `cute::Owned<Foo>` | locals, fields, returns |
| `child Foo` | field whose object has `self` as its Qt parent (from `tree ... as name` or `child` declarations) | `cute::Child<Foo>`: aborts with a message when the object is gone | fields only |
| `weak Foo?` | does not keep it alive, reads as null after deletion | `QPointer<Foo>` | locals, fields |
| `Foo` | borrowed for the current call | `cute::Checked<Foo>` | locals, parameters, containers that are not fields |

A downcast is written `x as? Editor` and compiles to `qobject_cast`. It gives
the same object or nothing, so the checker treats its result exactly as `x`:
it cannot outlive what `x` is borrowed from, and a cast of a temporary object
cannot be kept. There is no unchecked `as`; `(x as? Editor)!` stops with a
message when the object is of another class.

Rules the checker enforces:

1. Constructing an object, `Foo(...)`, with no parent argument gives
   `owned Foo`. With a non-null `parent:` argument, or inside a `tree`, it gives
   `Foo` (borrowed): the parent owns it.
2. A parent argument of nullable type is an error ("parent may be null, so
   ownership is unknown"). Pass `null` explicitly or a non-null value.
3. Passing an `owned` value to a parameter marked `@transfer` in the bindings
   (for example `QLayout.addWidget`, `QWidget.setLayout`) releases the
   object. The variable keeps working as a borrowed reference afterwards,
   since the new parent keeps the object alive. This differs from a Rust move on
   purpose: it matches how Qt code is written.
4. A `child` field may only be assigned from `X(parent: self)`, from a `tree`,
   or from a local after `x.setParent(self)`. A layout of a widget is made with
   `QFormLayout(parent: self)`, which installs it; `setLayout` is not needed.
5. A borrowed reference cannot outlive its owner. The compiler follows each
   reference to the variable, field or temporary object that owns it, through
   lists, generic classes, `if`, `match` and function results, and refuses to
   store it in a variable of an outer scope or to return it. A new object
   without a parent has to be kept in a `let` before something refers to it.
   When the owner is moved or gets a new object, the references to the old one
   can no longer be used; a list or generic class holding one is checked at run
   time instead, unless the same function moves or replaces a local owner. A function call is assumed to return something that
   depends on every object passed to it. An object owned by a `class` instance
   depends on the variable that holds the instance (see below for instances a
   function handed out). For references without a run-time check (a QObject
   held as a base class that is not a QObject, and local closures), calling a
   function of the module that may replace an `owned` field ends them. Only an `owned var` field with a nullable type can be moved out of; it is
   null afterwards.
6. Borrowed references cannot be stored in fields, except inside an interface
   value, whose every use is checked (see "Interfaces"). A connection closure
   captures the sender and the connection context (`on obj.sig in ctx`) as
   plain pointers: Qt drops the connection when either dies, so those cannot
   dangle. Every other object it captures, and every object a stored closure
   (see "Function values") captures, is a checked or weak reference.
7. Generic QObject classes are rejected: moc cannot process class templates.
   Generic non-QObject classes are fine and lower to templates.

One case is left to the run-time check: a reference to an object that a
function or method returned, when a later call can have taken it out of the
owner. Such calls are a method that gives an `owned` result or is marked
`@releases` (`takeItem`, `takeChildren`), a function or method of the module and
a function value. So after `b.addItem(a.takeItem(0)!)`, replacing `a` does not
make the use certain to fail; the reference then depends on `b`, which was
handed an existing object, and replacing `b` is an error. A second name for the
owner itself, a field read, and a reference that no such call followed are
still errors. The run-time check does not see an item that was taken out and
passed on until a method lends it again (see the holes below).

The compiler reports a replaced or moved owner when the same function does it.
A call, a signal, Qt itself or a `deinit` can also delete or replace an object.
References are therefore checked at run time: a local or parameter is a
`cute::Checked<T>`, and using it after the object is gone stops the program with
a message. A nullable one is a `cute::Weak<T>` and reads as null. Functions of
the module return these too, so an object that is deleted with a local of the
function is noticed by the caller. A closure checks its result where it is used.
An `async fn`, a slot, an invokable method and an override of a Qt method return
a plain pointer; they check it once their locals are gone, so a `deinit` that
deletes the result as the body ends stops the program there
(`cute::Returning`). For a QObject the check is a `QPointer`.

Other objects, such as `QListWidgetItem`, carry a liveness token. Cute creates
them as `cute::Tracked<T>`, a subclass whose destructor marks the token dead,
also when Qt is what deletes the object; `cute::Owned<T>` marks it before it
deletes. A registry finds the token from a plain pointer. Qt may delete objects
while a coroutine waits, and not every item is watched (see the holes below),
so a reference to an object that is not a QObject cannot be used after `await`.

A reference into an object of a `class` instance that a function or method
handed out may be returned or stored in an outer scope. It is checked at run
time: whether somebody else keeps the instance is not known to the compiler.
This does not apply in closures, `async fn`, slots, invokable methods and
overrides of Qt methods, which return plain pointers.

A signal of Qt that sends an item ties it to the sender when the item says it
is in the sender. The first handler that Cute connects to such a signal of a
sender is preceded by a connection that does this (`cute::watch_sent`).

An item that Qt created has no destructor of ours, so it is watched against
the object that returned it. The bindings say which results belong to their
receiver (`@lends`, set in `bindings/qt6/overrides`): items of `QListWidget`,
`QTreeWidget`, `QTableWidget`, `QStandardItemModel` and `QGraphicsScene`, and
`itemAt` of a layout. Once that object is deleted, using the item stops the
program and a nullable reference reads null. An item returned by an item
(`child`, `parent`, `childItems`) goes with whatever its receiver goes with.
The registry records this by the item's address, so plain pointers passed
through C++ keep the check, and all references to one item share the record:

- A call that takes the item out (`@owned` results such as `takeItem`,
  `takeRow`, `removeItem`) or that it is passed to (`addItem`, `addChild`,
  `setItem`) drops the tie, for the item and everything under it. The item is
  then checked only if Cute deletes it, until a method lends it again, which
  ties it to the new owner, also for references made before. Qt ignores an item
  that is already in a widget without saying so, which is why adding one does
  not tie it to the receiver.
  It also ignores an item for a place that does not exist (a negative row, a
  row past the end of an insert, a cell outside a table) or, in a
  `QFormLayout`, one that is taken. Cute gave the item away, so the call deletes
  it (`Dropping::refuses`, `refused_by_layout`).
- `takeAt` of the box, grid, form and stacked layouts gives an `owned
  QLayoutItem?`, so a result that is dropped deletes the item. A nested layout
  is such an item and also a QObject: once another layout has become its Qt
  parent, the owner of the item does not delete it, and when Qt deletes it the
  owner reads null. Methods that hand over a list (`takeChildren`, `takeRow`,
  `takeColumn`) give an `[owned T]`, which deletes what nothing else takes.
- A tie only says what the bindings know. A result that the receiver does not
  own (`QGraphicsView.itemAt`: the scene owns it) has no rule.
- `clear()` of the four item classes marks what they lent as deleted, after the
  call. What is lent during the call, by a handler, is new. `headerItem` and
  `invisibleRootItem` of a tree stay (`@lends_kept`), and so does, as far as the
  check knows, an item reached through one of them.
- `QFormLayout.takeRow` returns a struct, so it drops all ties of that layout.
- `destroyItemGroup` deletes the group it is given (`@destroys`), so the group
  is marked as deleted after the call. Its items move to what held the group.
- A call that deletes some of the items (`@drops`: `removeRow`, `removeColumn`,
  `setRowCount`, `setColumnCount`, `setItem` over an item, `clearContents`, the
  header setters, `removeWidget`) is wrapped in a `cute::Dropping`. It lists the
  items the receiver holds before the call and after it, and marks those that
  are no longer there as deleted. The other items are not affected. This reads
  every cell, so it costs time in proportion to the size of the table or model,
  and only in a program that has an item recorded. `removeWidget` and
  `QFormLayout.removeRow` name what goes, and only that is looked for; what is
  left of their cost is Qt's own, which searches the layout on every call
  (16,000 widgets removed one by one: 1.4 s).

Lists, sets, maps and generic classes are checked the same way. The element
type of `[T]` is `cute::Checked<T>`, that of `[T?]` and `[weak T?]` is
`cute::Weak<T>`, and a generic class gets the same types as its arguments.
Reading an element of `[T]` whose object is gone stops the program; a `for`
loop over it stops there too, whether or not the body uses the element. A
nullable or weak element reads as null and keeps its place, and `live()` gives
the objects that are still there. Counting, comparing, searching and removing
never stop: two references are equal when they are to the same object, and a
reference to a deleted object equals no reference to a live one.
`first()`, `last()` and `takeFirst()` have a nullable result, so for a deleted
element they give null.

Qt, QML and overrides of Qt methods fix their signatures with plain pointers
(`QList<T*>`). The compiler converts there, in both directions, so a list from
`children()` is checked from the moment Cute receives it.

Known holes, where a deleted object can be used without a message, or memory
stays:

- An item that Qt created is deleted while its owner lives by something other
  than a `clear()` or `@drops` call written in Cute: the layout item of a widget
  that is destroyed, a row Qt removes by itself, `delete` in C++. Qt gives no
  notice of these. (A method taken as a value or connected to a signal does mark
  what it deletes.) The same holds for an object from a factory such as
  `clone()`, whose token only Cute's own calls mark.
- Such a deleted item leaves its record behind. If Qt puts a new item at that
  address and it reaches Cute other than from a lending method or a signal (an
  override, say), it shares the record, and deleting or clearing the old owner
  while that reference is held stops the program although the item is alive.
  Without a notice from Qt the two cannot be told apart.
- An item that Cute got from an override, a method without `@lends`, or a signal
  connected from C++ or QML is not checked unless a lending method returned it
  before: nothing says who has it.
- An item that C++ code of the program moves without a binding Cute knows about
  stays tied to the old owner, because Cute does not see the call.
- An item that was taken out or passed to another object is not checked until it
  is lent again, because Qt may ignore the call without saying so.
- With more than 64 records, those that no reference holds are dropped, so that
  the registry does not grow with every item ever seen. A plain pointer to such
  an item is then unchecked until it is lent again.
- A QObject held as a base class that is not a QObject (`QLayoutItem`,
  `QGraphicsItem`, `QPaintDevice`) is checked through `QPointer`, but a local
  closure or coroutine may still hold its plain pointer. For these types the
  compiler also predicts replaced owners from the names of the functions called,
  also for the lists and generic classes that hold such references, and a
  reference of such a type cannot outlive a handed-out instance.
- A list that Qt or QML hands to Cute is checked from that moment. An object
  that was already deleted then cannot be told from a live one.
- A list passed to Qt is a copy of plain pointers. A deleted object in it stops
  the program before the call for `[T]` and is null for `[T?]`; an object that
  Qt itself deletes during the call is not noticed, because Qt reads the copy.
- A local closure that captures a reference and is called after an `await` is
  not refused as a direct use is, since it is checked like any other use. What
  the checks above miss stays.
- A cycle of instances that the compiler does not see (through a list, a
  method that stores its parameter, several functions, two branches that run in
  different rounds of a loop or a field that is no closure) leaks, as with any reference counting. A `--checked` build counts the
  instances of each `class` and names what is left when `main` returns.
- A function whose object is deleted while it awaits another `async` function
  keeps its frame until that one ends, because a QCoro task cannot be cancelled.
- A `deinit` that an object set off itself by being deleted, reaching back
  through a `weak` reference, finds the fields that hold code empty once the
  object has let go of them. Using one stops the program with a message. Inside
  an enum case or a `Result` such a field is not checked and the use crashes: a
  test there would have to be made at every `match`.
- An argument that Qt keeps as a plain pointer and does not watch is tracked
  only where the binding marks it `@uses`: the devices of streams, readers,
  writers, movies and painters, and the printer of a print dialog or preview.
  Neither its owner nor `deleteLater()` deletes such an argument while the
  object that was given it lives and has not been given another. A picture that
  is a value (`QImage`, `QPixmap`, `QPicture`) cannot be kept that way: the
  program stops with a message when one that is a variable, a parameter, a name
  of a loop or pattern or a field of an object goes away while a painter is
  painting on it, and when it is assigned, also null, or gets other data in
  place, as by `load`. Still not tracked: a device or printer that a Qt object deletes, such
  as the printer of another dialog; and a picture that is a field of a `struct`
  that goes away or is assigned as a whole.
- Where Qt keeps such a pointer to something it is handed, the argument is
  taken over instead (`@transfer`): the shared renderer of `QGraphicsSvgItem`,
  the added shader of `QOpenGLShaderProgram`, the share context of
  `QOpenGLWindow`. One of those without a parent is never deleted. Taking over
  does not help with a renderer that another object deletes, such as that of a
  `QSvgWidget`. An item of a `QHelpContentModel` is not watched when the model
  builds its contents again.
- A widget added to a layout that no widget ever gets has no owner and leaks.
  Deleting it with the layout would delete one that the program may still show
  or use elsewhere.
- The two items that `QFormLayout.takeRow` hands back are in a struct, which
  cannot own them, so their wrappers leak (the widgets keep their parent).

### A method that deletes the object it runs on

A method can delete `self` through an owner it reaches, a signal, a stored
closure or a list that owns it. Every `class` and `object` has a
`cute::Selves`, the list of the methods that are running on it, whose
destructor tells them that the object is gone, whoever deleted it. A method
that has to check links a `cute::Running` into that list and reads `self`
through it: each use stops the program when the object is gone. Deleting and
then not touching `self` is fine, and `removeLater` is still the way to remove
an element that goes on working.

The code of Qt that sends a signal has no such list, and often goes on with the
sender after its handlers. So while a handler of a signal of Qt runs
(`cute::Sending`), an owner that lets go of the sender, or of a QObject above it,
hands it to the event loop, which deletes it when it runs next: until then a
`weak` reference still reads the object, and its `deinit` has not run. Without
an application object it is deleted at once. A function that waits for a signal
goes on when Qt is done with it, so it needs none of this.

Only a method that can delete something checks (`crates/cutec/src/deletes.rs`,
`can_delete`): one that assigns or removes anything but plain data, emits a
signal, calls a function value, calls a non-`const` method of a Qt object,
creates an object, waits, or calls a function or method of the module that does,
by name. The others are the same C++ as before, so their calls cost nothing.
A method that checks pays two or three stores on entry, as many on return, and
one test at each use of `self`. Counted with callgrind over a million calls of
a method with a function value call and four other uses of `self`, at -O2: 19
more instructions per call with g++ 15, 22 with clang++ 21. A loop over a
method that cannot delete runs the same number of instructions as before.

A handler connected in a method is such a body of its own. One that Qt does not
disconnect when `self` dies, because neither its sender nor its context is
`self`, holds `self` as a checked reference.

### Arguments that delete what the call works on

C++ evaluates what is left of the `->` before the arguments, so in
`a.b?.f(x.drop())` a plain translation reaches `a` and `b` first and calls on
whatever `drop` left there. When an argument can have an effect, the arguments
of a call through `?.` or of a method that changes a value in a field are
stored first. A nullable object is held as a checked reference meanwhile, a
class instance as a second reference that keeps it alive, and a nullable value
that the method changes is read again, stopping the program when it is now
null. `f(n, n)` with two `owned` parameters moves `n` once and passes null for
the other, which stops at its first use.

### Objects that a Qt call takes over

A function can pass an object it only borrows to a parameter marked
`@transfer`, while the caller still has the `owned` variable, field or list for
it. The compiler wraps every such argument in `cute::taken<T>`, which records
the address of the object with a running number (`cute::Takeovers`). A
`cute::Owned` remembers the number it saw when it got its object, and one whose
object was taken later deletes nothing. An `Owned` made afterwards, from what
`takeItem` returns, owns the object again.

The other choice was to make such a parameter `owned T`. That refuses ordinary
programs: a helper that adds a borrowed item taken from another widget, and a
caller that goes on using the variable it passed to the helper.

### Collections that own their objects

`[owned T]` is `cute::OwnedList<T>` and `[K: owned T]` is `cute::OwnedMap<K, T>`
(`runtime/cute/collections.h`). The list keeps the `cute::Owned<T>` of each
element and, beside it, a `QList<cute::Checked<T>>` of the same objects. Reading
goes through that second list, so converting to `[T]` costs a reference count
and `for` runs over a list that later changes do not reach. An element costs one
`Owned` and one `Checked` (72 and 48 bytes, as measured for the design).

Every removing call updates both lists before it deletes, and reads no member
after a delete, so a `deinit` can change the list, clear it or delete whoever
holds it. A class with such fields gets a destructor that runs `deinit`,
disconnects its connections and then empties the lists, last declared first,
until all are empty. The fields are all still there while elements go.

An `object` does the same with its `owned` fields, after the lists, and then
moves out whatever else holds code (class instances, interface and function
values, structs that hold them), so that none of it is destroyed by C++ after
a field that its `deinit` reads. With a base class this has to happen before
the fields of the derived class go, so such an object does it in `cute_end`:
`deinit`, its own fields, then `cute_end` of the base, all called from the
destructor of the most derived class. A `deinit` of such a base class therefore
runs while the object still is of the derived class, and a method it calls on
`self` is the override.

`[child T]` is a `QList<cute::Checked<T>>`: Qt owns the objects, and the list
only says which ones the field means.

The checker treats an owned list like an `owned` value: references read from it
cannot outlive it, moving it ends the name, and for element types without a
run-time check a removing call ends the references read before it. An `owned`
variable put into a list keeps referring to the object, and putting it in a
second time is an error, also after only one branch of an `if` did.

A list that goes to a `@transfer` parameter is emptied into the call. A borrowed
list of objects that are not QObjects cannot go there: nothing would say who
deletes them. A list that comes back from an `@owned` call keeps a null entry
(an empty cell of a model) as an element that reads as deleted, and passing such
a list back to Qt stops the program.

### Function values

A function type lowers to `cute::Fn<R(A...)>`, a shared pointer to a
`std::function`. A call takes a copy of the pointer first, so a callback that
clears or replaces the field holding it finishes on the closure it started. An
empty one is null.

A closure is local (`[&]`, its type cannot be written) or stored. A stored one
is a `cute::Fn` whose lambda captures by value: values are copied, an object is
a `cute::Checked<T>` or, when nullable or weak, a `cute::Weak<T>`, an instance
of a class is a `std::shared_ptr`, `self` of an object is a
`cute::Checked<Self>`, and `self` of a class is a `std::weak_ptr` that the
closure locks on entry. A stored closure never owns an object. An `async`
closure copies its captures and parameters into the frame of an inner
coroutine, so that clearing the field that holds it while it waits frees
nothing the coroutine reads.

A parameter of function type is only called unless it is `@stored`. That keeps
closures over `var` locals legal where the callee cannot keep them. It is
passed by value: a reference could be into a field that the callee replaces.

An object of a type that is not a QObject can be captured unless Qt hands out
objects of that type (or of a class derived from it) that it created itself:
those have no liveness token. `cute::kept` also stops a capture at run time when
the registry has no token for the object.

A call of a function value may replace any `owned` field that some closure or
function used as a value in the module replaces; the compiler applies this as it
does for calls of functions (rule 5).

### Objects that QML sees

QML has its own owner, the JavaScript engine, which collects the parentless
objects that methods return to it. In a program that runs QML (a `@qml` object,
or `import Qt.Qml` or `Qt.Quick`) the declared type decides who owns what an
`@invokable` or a slot returns:

- `T`, `T?`: C++ keeps the object (`QJSEngine::CppOwnership`). An object that
  QML already owns stays QML's.
- `owned T`, `owned T?`: QML gets the object and collects it when nothing refers
  to it. A Cute caller of the same method owns the result as usual.

QML can also pass `null` for any object parameter. An `@invokable`, a slot of an
object QML can reach, or a signal that QML emits stops the program when the
parameter is not nullable, with the name, parameter and line. For a signal that
is a connection made first in the constructor, ahead of the Cute handlers.

QML also converts what it passes without saying so: `"a"` becomes `0`, and
`[{ x: 4 }]` a list with a default struct. So a method that QML calls with
such a parameter takes a `QVariant` and converts it itself
(`cute::from_variant`), and reports what does not fit with
`QJSEngine::throwError`. The same method carries the values QML cannot read,
`std::optional` and `QHash`. An enum of the program is converted the same way,
because QML passes any number for one; the header of the enum says how many
cases it has (`cute_cases`). A property or struct field that holds such an enum
is a `QVariant` in the meta-object, so that writes are checked too. It cannot be an overload: two methods that differ
only in their result do not compile, and moc clones methods with default
arguments. The Cute implementation therefore has another name, under the
`cute_` prefix that user code cannot use, and Cute calls it directly, with no
conversion. A method and its overrides are renamed together.

The interface is what the `@qml` and `@invokable` objects name, checked in
full, and then the subclasses of those, because C++ can hand QML one where the
base is declared. In a subclass that only came along, a member that QML cannot
use is left as it is, so that such a class stays valid.

A signal cannot be converted on the way, so one with a nullable, map or enum
argument exists twice (the QML one takes a `QVariant` for every argument that
needs checking), and `cute_emit_name` emits the QML one and then the typed one. So that
an emission by QML reaches Cute handlers, the constructor first connects the
QML signal back to the typed one. That connection must skip the emissions that
come from Cute. Qt runs QML handlers before C++ connections, and a handler can
emit again, so nothing stored in the object can say which emission the
connection is looking at. The QML signal therefore has a last argument,
`cute::Origin`, which names the object when its Cute code emits. It has a
default, so QML emits without it.

### Classes over Qt classes that are not QObjects

An `object` may derive from a Qt class that the bindings mark `@subclass`:
graphics and layout items, list, tree, table and standard items, user data and
undo commands. The design is in `docs/design/plain-qt-objects.md`, with what was
built differently at its end.

Such an object is owned by whatever Qt gives it to, or by the program while
nothing has it. Qt may delete it at any time, so its address is recorded.
`cute::Enroll` is the first base and records the range of the object;
`cute::Retire`, the first member, marks the record dead when the object is being
destroyed. A reference looks its record up, and one of a Qt base type finds the
same record. A graphics item that is also a QObject is watched through a
`cute::Listed` member.

Every call that takes an item from the program or hands one back goes through the
same record (`cute::Owned`, `@owned`, `@hands_back`). The owner is asked of Qt
when it matters (`parentItem`, `scene`, `listWidget` and so on) rather than
remembered. An item is not deleted while one of its methods that Qt called is
running (`cute::InItem`): the deletion waits until that method has returned.
`paint` may not remove items, and deleting the item whose handler is running
through `clear()` of its owner stops the program.

### Qt threads

A `QThread` or a `QRunnable` given to a pool runs code on another thread, and
nothing checks what it touches. Deriving from `QThread`, constructing one (or a
Qt class derived from it) and naming `moveToThread`, `QThreadPool.start`,
`tryStart`, `startOnReservedThread` or `QQuickWindow.scheduleRenderJob` is an
error outside a declaration marked `@unchecked`. The check is where `lower.rs`
resolves a member (`starts_thread` in `symbols.rs`), so a method taken as a
function value is refused too. C++ bound with `@cpp` is not looked at.

## Generics

A generic function lowers to a C++ template in the generated header, after the
declarations of all files, where the member functions of generic classes are.
Every call writes the template arguments, so C++ deduces nothing. They are the
types that lists and generic classes hold: `cute::Checked<X>` for an object,
`cute::Weak<X>` for a nullable one, also in the signature of a function type
that mentions the parameter, where a call passes it as `X?`. Parameters and locals of type `T` are
therefore checked references without further code in the body, and a result of
type `T` is read back as a plain pointer and checked at the call. An `async`
function returns `QCoro::Task<cute::plain_t<T>>`, the plain pointer, and puts a
bare `T` parameter into its `cute::Guard` through `cute::watched`.

A coroutine whose object was deleted while it waited is ended by an exception,
`cute::Stopped`, thrown by the check after the `await`. QCoro hands it to each
caller that awaits, so the whole chain unwinds and its frames are freed. Until
this existed the frames stayed suspended and were never freed (measured: 1,000
stopped pairs kept 2,000 locals and 8.8 MB). No code of the program catches it;
destructors run, and with them `deinit`.

A wait for a signal would not end when its sender is deleted, or when an object
of the function is deleted and the signal never comes. `cute::UntilDeleted`
connects to `destroyed` of the sender and of each object in the function's
`Guard`, and ends the coroutine from there. What stays: a function whose object
went while it awaits another `async` function keeps its frame until that one
ends, because a QCoro task cannot be cancelled. A callee that works on the same
object stops itself, and the caller with it.

`async fn main` runs on the application that `cute::run_async` creates, and a
construction of an application class lowers to `cute::application<T>()`, which
does not own it. The body starts before the event loop, so an `exec` before the
first `await` is the application's own. Later ones run a `QEventLoop` inside it
(`cute::exec`). `QCoreApplication::exit` ends both loops, so `run_async` enters
the outer one again when the body still waits.

QCoro's `return_value` moves what `co_return` names, also out of an lvalue. So
generated code writes `co_return cute::returned(x)`, which hands a copyable
lvalue over as `const &`. Only a variable that ends with the function or closure
and an explicit `std::move` are written bare. Awaiting a task moves the result
out of it, so `cutec` counts an `await` of a variable as a move.

`cutec` checks a generic body once, with `T` unknown, and records what it needs
of each parameter (`generics.rs`). A function must name these as constraints.
A generic class names nothing, so the records are kept per member, because C++
compiles a member of a class template only when it is used. Uses of generic
declarations inside generic ones pass the records on until nothing changes;
every use with concrete types is then checked. The C++ compiler is left with
nothing to reject. Constraints are not repeated as C++20 concepts, since a
second statement of a rule could disagree with the first.

Two things `async` and connected closures need are recorded the same way, also
for functions, because no constraint names them: that `T` holds no object, or
only a QObject that can be watched.

A declaration that reaches itself with a larger type argument is refused: C++
would instantiate it without end.

A generic function never owns a `T`. The result of a call depends on every
object passed to it (rule 5 above), and a generic class among the arguments
counts as keeping the others.

A generic class whose methods compare elements may be used with a function type:
two function values are then equal when they are the same value.

## Interfaces

An interface lowers to a plain C++ struct of pure virtual functions with a
virtual destructor and no `Q_OBJECT`. A `prop name` requirement is
`cute_get_name()`. A conforming `class` or `object` derives from it, an object
after its one QObject base. A `struct` has no base, so it stays an aggregate.

A default method is one template, `cute_5Store_summary(Self *)`, checked once
against the interface. A conforming type gets members that answer for what it
does not declare itself: the defaults, the `prop` getters, and methods that a
base of an object declares, which C++ does not count for another base. A method
that QML calls has another C++ name, so it gets such a member too.

Where Qt declares a `const` virtual of the required name (`sizeHint`), the
object gets a non-const forwarder that calls it and a `using` declaration so the
Qt one is not hidden.

An `async` requirement `load` is the virtual `cute_async_load`, which gives a
`QCoro::Task`. It has another name than the method because a plain `fn load`
may meet the requirement, and C++ cannot have both. Each conforming type gets a
`cute_async_load` that calls its `load`, and returns a finished task when that
is a plain `fn`. A call through the interface or through `T: Iface` goes to
`cute_async_load`, a call on the type itself to `load`. The body of an `async`
default method holds a `shared_ptr` to the instance of a `class`, or guards the
object, like any other `async` method.

A signal requirement is `cute_on_<signal>(context, std::function)`, which the
object answers with `QObject::connect`, and the interface then also has
`cute_object()`. `Test.spy` through an interface asks for the `QMetaMethod`
(`cute_signal_<signal>`). QCoro needs the signal as a C++ member pointer, which
the caller does not have there, so `await` uses `cute::Emission`, which
connects through `cute_on_<signal>` and disconnects at the first emission. A
connection holds a `borrowed()` copy of its own sender or
context, one that does not keep a taken-over object alive.

`<T: Store>` uses no virtual call: the body reaches the object through
`cute::via`, which works for a struct value and for every kind of reference.

A value of an interface type is a `cute::Any<I>`: the pointer to the object,
a `shared_ptr` that holds a class instance or the `cute::Owned` of an object
that was taken over, and a `cute::Watch` that notices a deleted object. Its
constructors tell the three cases apart by the C++ type of what is put in, and
an `Owned` temporary is moved in while an `Owned` variable is borrowed.
`operator->` checks the object and returns a proxy that holds a copy of the
`shared_ptr` until the end of the call, so a call costs that copy and the
check. Arguments with effects are stored before the check. Because every call
checks, the borrow checker does not end such a borrow when its owner is
replaced; it still rejects a value that certainly outlives its owner. A test
file prints a failing comparison with the object's class and name, or the
interface.

Interface structs come first in their header, before the headers it includes.
Two files may then refer to each other: what an interface mentions only has to
be declared by then, and what derives from it needs it defined.

## Errors

Qt documents that throwing an exception out of a slot invoked by a signal is
undefined behaviour, so Cute errors are values, not C++ exceptions.

```cute
enum IoError { Open(String), Decode }

fn readConfig(path: String) -> Result<String, IoError> {
    let f = QFile(path)
    if !f.open(QIODevice.ReadOnly) { return Err(IoError.Open(f.errorString())) }
    Ok(String.fromUtf8(f.readAll()))
}

let text = readConfig(path)?                 // early return on Err
let text = readConfig(path) else { "" }      // handle locally
match readConfig(path) {
    Ok(t) => use(t)
    Err(IoError.Open(msg)) => log(msg)
    Err(IoError.Decode) => log("bad encoding")
}
```

Lowering: `cute::Result<T, E>` (a small header-only type in `runtime/`, since
`std::expected` needs C++23 and the baseline is C++20). A signal handler or slot
handler (`on ... { }`) or slot cannot return a `Result`: errors must be handled
before control returns to the event loop, and the checker enforces that.
An unused `Result` is a compile error.

## Background jobs

`background f(x)` gives a `cute::Job<R>`, and `await background f(x)` a `R`
that stops the function like any wait when the job is cancelled. Lowering
(`lower/jobs.rs`) checks what crosses, copies each argument into a variable of
its own and moves those into the lambda that
`cute::background` or
`cute::run_in_background` runs. A function with a trailing `Sink<P>` is
started with `cute::stream<P>`. `Sink` can be written only as a parameter's type,
is no type argument and is not captured by a stored closure; `P` must be able to
cross. A generated `main` records its exit code before
the application object goes, for the `std::_Exit` below. `crate::background` decides which functions may
run there. It is deny by default: while a body is lowered, each name, member and
call that was looked at is marked, and the walk over the body takes a node
without a mark as unsafe; the type of every value and variable must be one a job
may hold. A job holds only what it made itself: its arguments are values, and no
unmarked static function or constant can be read, so every object, class
instance and function value in it comes from code that is followed. Creating a
type is a body of its own (`T()` in a chain): field defaults, `init`, `deinit`,
handlers, overrides and the same of its bases. A call of an overridden or interface method is
a call of every version. Generic bodies are analysed once, with `T` accepted:
the values of `T` were checked where the job got them, and a method of a
constraint is an interface call. A constant is a body of its own. A module is
analysed alone: `@background` is what another module may rely on, and marked
methods, with every version of them, are checked where they are declared.
The calls then form a graph over the files of the module, and the first unsafe
step found on each path gives the chain in the message. A construct that lowering
learns later is refused in jobs until it is marked.

`runtime/cute/background.h` runs jobs on a `QThreadPool` of its own
(`max(2, idealThreadCount)` threads, 8 MB stacks). A job's state (flag, result,
queue of a stream, waiting coroutines) is shared by the job and its handles. The
job's thread never resumes a coroutine: it puts the state on a list and posts an
event without content to an object on the main thread, which resumes those that
wait. Every handoff goes through `std::mutex`, which ThreadSanitizer sees; Qt's
own locks and queues it does not. Cancelling is a flag the job looks at
(`cancelled()`, `send`). The last handle dropped cancels, and so does the
deletion of an object the awaiting function works on. Before the application
object is destroyed, every job is cancelled and given two seconds; then the
process ends with `std::_Exit`. `tests/background` drives this from C++ and
`scripts/test_background.sh` also runs it under ThreadSanitizer, with two races
made on purpose that have to be reported.

## Constants

`let name: T = value` at the top level becomes a function in the namespace
`cute_const` that returns a reference:

```cpp
const QString &cute_const::title() {
    static const QString *const value = new QString([]() -> QString { ... }());
    return *value;
}
```

The value is made on first use, so there is no order of initialisation between
files to get wrong, and `QFont` or `QColor` are made after the application. The
object is never destroyed, so no destructor runs after the application is gone.
A `static` local that needs itself would be undefined behaviour, so the compiler
refuses every way from a constant back to itself, over the names used by
initialisers, functions, methods and field defaults. Constants hold no objects,
which keeps them out of the ownership rules: a read is a value like any other.

In a named module the function is `::Name::cute_const::title`, declared with the
module's export macro in the header of its file. The value is in the `.cute.cpp`,
so changing it recompiles no importer; inline and template code of the library
calls the function like everyone else. An importer includes the header and
declares nothing itself.

## Named modules

A library target with `MODULE Name` is a module of its own
(docs/design/modules.md has the reasons). The mechanism:

- **Canonical names.** Every top-level declaration of a named module is called
  `Name.x` from the start, also inside the module. `resolve.rs` rewrites the
  syntax tree before the symbol table is built, so the rest of the compiler
  keys everything by one string and needs no module id. A program without
  modules is not rewritten, and its C++ is unchanged.
- **One check per module.** `modules::build` checks the units of a manifest in
  dependency order with the same function whether a module is compiled or only
  imported (a test compares both). An importer takes over the declarations, the
  generic requirements, the QML interface and the application class of each
  module it uses. Analyses that change a declaration (adapted returns, `const`,
  `raw_return`, conformance) run only on a module's own declarations.
- **Effects.** What a call may replace is recomputed by name over the syntax
  trees of the module and of everything it uses. In a named module an extra
  node stands for code of unknown importers: it replaces what public functions
  and methods replace and every public owned field, and is called by function
  values, interface methods and `@virtual` methods. This is conservative in
  both directions of a name clash, since effects are keyed by bare method
  names.
- **C++.** A named module is a namespace. Its files are
  `Name.stem.cute.h`, `.cute.tpl.h` (template bodies, included only by files
  that instantiate them) and `.cute.cpp`, flat because `qmltyperegistrar`
  includes headers by file name, and `Name.export.h` with `CUTE_API_Name`.
  Importers write `::Name::x`; inside the header declarations moc reads, the
  leading `::` is left out so that both sides record the same type name.
- **Shared libraries** are built with hidden visibility. The runtime's one per
  process state (the registry of living objects, `argc`, `argv`, the async loop
  flag) is marked with default visibility; without that a library and its
  program each have a registry and a deletion in one is unknown to the other.
  Windows DLLs cannot share it, so CMake refuses shared modules there.
- **Build.** The custom command of a target depends on its sources, the sources
  of every module it uses, the manifests, the bindings and the compiler. Files
  are written only when their text changes, so a body edit in a library
  re-runs `cutec` for importers without recompiling their C++. Unix Makefiles
  have no `restat`, and re-run `cutec` on every later build until the outputs
  are newer.

Limits:

- A change to a declaration of a library, private ones too, recompiles the
  files that include its header.
- Importers are not refreshed in the editor until they change.
- A module cannot be installed for another build tree: importers read its
  sources.
- Two QML elements of one name from two modules need `import X as Y` in QML.

## Bindings: how Cute sees the Qt API

Qt has no introspection data covering its whole API, so bindings come from two sources, merged by a tool called `cute-bindgen`:

1. Qt's installed metatypes JSON (`/usr/lib/x86_64-linux-gnu/qt6/metatypes/`).
   Checked on this machine with Qt 6.10.2: it lists properties, signals, slots,
   invokables and enums for QObject classes. It does not list ordinary methods
   (for `QPushButton` the `methods` list is empty) and has no entry at all for
   value types such as `QString`.
   Properties are taken from here.
2. libclang over the Qt headers, for everything else: plain methods,
   constructors, overloads, default arguments, value types, templates, enums
   in namespaces. libclang 21 is installed at `/usr/lib/llvm-21/lib/libclang.so`.

Ownership is the part neither source records. Qt's documentation says "takes
ownership" in prose only. `cute-bindgen` applies one heuristic (a parameter
named `parent` of QObject pointer type is a parent parameter) and reads
hand-maintained override files for the rest (`addWidget` transfers, `setModel`
does not). PySide's typesystem XML files already record this for most of Qt and
are a good reference while writing overrides. They are LGPL-licensed, so
copying their data into this repository needs a licence decision; reading them
as a reference does not.

Output is `.qapi` files in Cute syntax (shortened here):

```cute
@cpp(header: "QtWidgets/QBoxLayout")
extern object QBoxLayout: QLayout {
    init(arg1: QBoxLayout.Direction, @parent parent: QWidget? = null)
    fn addStretch(stretch: Int32 = 0)
    // how a widget nested in a tree attaches
    @tree_child fn addWidget(@transfer arg1: QWidget?, stretch: Int32 = 0, @optional alignment: Qt.Alignment)
}
```

The generated `.qapi` files are committed, so users of Cute do not need libclang.
`make bindings` regenerates them and `make check-bindings` compares them with the
installed Qt. A function is left out when Cute cannot spell one of its required
parameters or its result (raw buffers, function pointers, templates).
`cute-bindgen --report FILE` lists what was left out and why, one line each with
module, reason and signature: functions, classes, enums, and what an override
rule removed. Private and deprecated functions are not listed.

C++ passes some values in ways Cute has no types for, so the binding says how:

| Attribute | C++ parameter or result | Cute |
|---|---|---|
| `@cstr` | `const char *` | a `String`, converted to UTF-8 for the call |
| `@cptr` | `const T *` that is only read | a `T`, whose address is passed |
| `@out` | `T *` that is written | a `var` of type `T` |
| `@outref` | `T &` | a `var` of type `T` |
| `@view` | a view or `const char *` result | a `String` or `QByteArray`, copied at once |
| `@nullable` | a text whose null differs from empty | a `String?` or `QByteArray?` |

A `T *` followed by a length is a buffer and stays unbound. `QVariant`
conversions are declared by the module of the converted class, as more
constructors and `to...` methods of `QVariant`. An
override rule that matches nothing is an error, so rules cannot go stale.

## Compiler architecture

Implementation language: Rust. One static binary for the compiler, good
libraries for parsing and diagnostics, and `clang-sys` for the binding
generator. (Go would also work; Rust wins on enums and pattern matching for the
type checker.)

Pipeline:

```
.cute ──lex──▶ tokens ──parse──▶ AST ──resolve──▶ (with .qapi) symbol table
      ──check──▶ types, nullability, ownership ──lower──▶ C++ IR ──emit──▶ .h + .cpp
```

- Each `.cute` file produces one header and one source file. Headers with
  QObject classes go through moc, which CMake's AUTOMOC already does.
- The compiler does not generate moc output itself. moc's output format changes
  between Qt versions (`Q_MOC_OUTPUT_REVISION`), and running the real moc keeps
  Cute compatible with Qt Creator, qmltyperegistrar and the QML tooling.
- moc and the QML type registration compile a header on its own, and need the
  objects that its members refer to defined. A header whose members refer to
  types of another file therefore starts by including those headers. Two files
  can refer to each other: the headers included this way skip that first part,
  and moc, which reads includes for macros, skips it too. Value types are still
  included after it, and two files that store each other's values are an error.
- Emitted code carries `#line` directives so gdb, lldb and compiler errors point
  at `.cute` lines.
- Emitted code must build with `-Wall -Wextra -Werror` under both GCC and Clang.

Environment gotcha found during this check: the `moc` on `PATH` here is Qt 5's
(`moc 5.15.18`); Qt 6's is `/usr/lib/qt6/libexec/moc`. The build integration
must take moc from `find_package(Qt6)` and never from `PATH`.

Build integration is a CMake module:

```cmake
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
qt_add_executable(counter)
cute_target_sources(counter main.cute counter_window.cute)
target_link_libraries(counter PRIVATE Qt6::Widgets)
```

`cute_target_sources` adds a custom command that runs `cutec` and adds the
generated files to the target, so AUTOMOC and `qt_add_qml_module` see them like
hand-written C++.

Baseline: Qt 6.5 or newer, C++20, CMake 3.21 or newer. Tested here against
Qt 6.10.2, GCC 15.2, Clang 21.1, CMake 4.2.

### What a build costs

Most of the time of a C++ compile of generated code is spent in headers. For
`apps/ledger`, clang's `-ftime-trace` on the largest generated file showed 11.0 s,
of which 6.3 s were `cute/runtime.h` and the Qt Core headers it includes. So a
target of four or more `.cute` files precompiles that header
(`CUTE_PRECOMPILE_HEADERS`, on by default, turns it off). The Qt Widgets headers
are left out: they saved little more and took three times as long to precompile.
The test programs of a target share one compiled copy of the application
(`cmake/CuteTest.cmake`).

## Repository layout

```
Makefile                 build, test, lint, verify
Cargo.toml               workspace
crates/cutec/            compiler
crates/cute-bindgen/     .qapi generator (libclang + metatypes JSON)
runtime/cute/            header-only support: runtime.h, async.h (QCoro)
bindings/qt6/            generated .qapi files + overrides/
cmake/                   CuteConfig.cmake
tests/parse/             parser golden tests
tests/check/             programs that must type-check
tests/fail/              programs that must fail, with expected diagnostics
tests/emit/              golden C++ output
tests/run/               compile, build with CMake, run, compare stdout
tests/modules/           checks of programs with several modules
tests/cmake/             other ways to write the CMake file
examples/
```

Test layers, cheapest first: parser goldens, checker pass/fail cases with
expected diagnostic text and span, emitted-C++ goldens, then end-to-end run
tests that build with CMake and compare stdout. Widget tests run with
`QT_QPA_PLATFORM=offscreen` so they work without a display.

## Milestones

Each milestone ends with a command that proves it.

| # | Scope | Done when |
|---|-------|-----------|
| M0 | Makefile, cargo workspace, CMake module, `hello.cute` with functions and `qDebug` | `make verify` builds `examples/hello` and its stdout matches |
| M1 | Core language: `fn`, `let`/`var`, control flow, structs, enums, `match`, string interpolation, `[T]`/`[K: V]`, hand-written QtCore `.qapi` subset | `tests/run` corpus passes on GCC and Clang |
| M2 | `object` types: `prop` with notify, signals, `on` handlers with automatic context, parents, then `tree` blocks and bindings | signal/property run tests pass; generated headers pass moc with `-Werror` |
| M3 | Checker: null safety and the ownership rules above, diagnostics with source spans | every `tests/fail` case reports the expected error at the expected line |
| M4 | `cute-bindgen` for QtCore, QtGui, QtWidgets plus ownership overrides | the counter example above runs offscreen and a click test passes |
| M5 | QML: `@qml` objects, `qt_add_qml_module` integration | a QML app with a Cute backend object loads and updates a property |
| M6 | `Result` with `?`/`else`/`match` checks for unhandled errors, and `async` on C++20 coroutines | error and async run tests pass, including a network fetch against a local server |
| M7 | Tooling: formatter, language server, `--checked` mode | LSP answers go-to-definition and diagnostics in an editor test |

M0 to M2 is the smallest version that shows the idea working. M3 is where Cute
becomes safer than hand-written Qt, which is the reason to use it at all.

## Decisions

The open questions from the first draft are settled in `PLAN.md` under
"Decisions taken", with the milestone each one is needed by.
