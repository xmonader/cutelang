# Cute syntax reference

The examples in `examples/` are the normative source; this file states the
rules they follow so the parser and checker have one place to look.

## Lexical

- Comments: `// line` and `/* block */` (block comments nest).
- Statements end at a newline. A line continues when it ends with a binary
  operator, `,`, `(`, `[` or `{`, or when the next line starts with `.`, `?.`,
  `&&` or `??`. A next line that starts with `||` continues only when it is
  indented further than the line the expression began on, because `|| x` is also
  a closure without parameters.
- Identifiers: `[A-Za-z_][A-Za-z0-9_]*`. `_` alone is the discard pattern.
- Integer literals: `42`, `0x2A`, `1_000`. Float literals need a digit on both
  sides of the point: `1.0`, `2.5e3`. A literal that does not fit the sized
  integer it is given to is an error.
- Strings: `"..."` with escapes `\n \t \r \0 \\ \" \{ \} \u{1F600}`. `{expr}` inside a
  string interpolates; `\{` and `\}` are literal braces. An interpolated expression may
  contain string literals: `"{m["a"] ?? 1}"`. There are no character literals:
  a one-letter string does where Qt takes a string, and `QChar(97, 0)` (the low
  byte, then the high byte) makes a `QChar`.
- `"""..."""` may contain quotes. When the opening quotes end their line, the
  string goes over several lines: it starts on the next one and ends before the
  line break in front of the closing quotes, which stand on their own line. The
  indentation of that last line is removed from every line, and a line indented
  less is an error (blank lines are fine). Escapes and `{expr}` work as in
  `"..."`.
- `r"..."` and `r"""..."""` are raw: no escapes and no interpolation, for
  regular expressions, JSON and paths. `r"..."` ends at the next quote.

  ```cute
  let digits: String = r"(\d+)-(\d+)"
  let sample: String = r"""
      {"name": "a", "tags": []}
      """
  ```
- An empty text that a program writes is empty and never Qt's null string, which
  Qt SQL stores as `NULL`: `""`, `String()`, a `String` field or `prop` without a
  default, an interpolation whose parts are all empty and `join` of nothing.
  `"".toUtf8()` is an empty byte array that is not null either. A text that Qt
  returns can still be null, and `isNull()` tells.
- Reserved words: `fn let var if else for in while break continue return match
  struct enum class object import extern async await true false null self
  super`. The words that introduce members (`prop signal on tree init deinit
  slot override owned child weak private as`) keep that meaning only where a
  member or `as` can stand, and are ordinary names elsewhere. So do `test`,
  `setup`, `cleanup` and `assert`, which mean something in test files (see Tests).
- A type cannot take the name of a built-in type: `Int`, `Int32`, `Float`,
  `Float32`, `Bool`, `String`, `Unit` (what a function without a result gives),
  `Set` and `Result`.
- A name cannot start with `cute_`, which the generated C++ uses. A type name
  cannot start with `Q` and another capital, which is Qt's own style, and a
  `prop` cannot be named after a C++ keyword.

## Modules

All files of one `cute_target_sources` call (or one `cutec` command) form one
module and see each other's declarations in any order, without `import`.
`import Qt.Widgets` makes a Qt module visible; `Qt.Core` always is. The Qt
modules are `Qt.Core`, `Qt.Gui`, `Qt.Widgets`, `Qt.Network`, `Qt.Qml`,
`Qt.Quick`, `Qt.Sql`, `Qt.Svg`, `Qt.SvgWidgets`, `Qt.PrintSupport`, `Qt.Xml`,
`Qt.QuickControls2`, `Qt.QuickWidgets`, `Qt.UiTools`, `Qt.DBus`, `Qt.OpenGL`,
`Qt.OpenGLWidgets` and `Qt.Help`; each brings the modules it builds on. CMake links the
Qt libraries: a program with `import Qt.Sql` names `Qt6::Sql` in
`target_link_libraries`. When it does not, the C++ compiler stops with a
message that names the library.

Two files may name each other's types. They may not each store a value
(a `struct` or `enum`) of the other: in a field, a list in a field, an enum
payload, a default value, or a signature of a signal, slot or invokable.

### Libraries with a module name

A library gets a module name in CMake, and other targets list it in `USES`:

```cmake
add_library(catalog STATIC)                       # or SHARED
cute_target_sources(catalog MODULE Catalog catalog.cute)
target_link_libraries(catalog PUBLIC Qt6::Core)

add_library(checkout STATIC)
cute_target_sources(checkout MODULE Checkout basket.cute USES catalog)

qt_add_executable(app)
cute_target_sources(app USES catalog checkout main.cute)
```

`USES` names library targets that are defined earlier. It links them
(`PUBLIC` for a library, and `<target>plugin` when there is one), so no
`target_link_libraries` call is needed for them. It does not link Qt or QCoro:
a library whose public interface needs one (an `async fn`, a widget) links it
`PUBLIC`. `examples/15-modules` is a complete project.

A module name begins with a capital, holds only letters and digits, is not
`Qt`, `Cute`, `Test`, a word C++ reserves (`NULL`) or a name like Qt's classes
(`QList`), and is unique in
the build. It is the C++ namespace of what the module declares, so no
declaration may have the name of a module: a module `Catalog` cannot declare a
type `Catalog`.

### Importing

```cute
import Catalog
import Checkout

fn main() {
    let shelf = Catalog.Inventory()      // qualified, always allowed
    let basket = Basket()                // bare, when only one module has it
}
```

- `import M` makes the public types, enums and functions of `M` visible in the
  whole importing module, and loads the Qt modules that `M` imports. `M` must
  be in `USES`.
- `M.name` works in types, expressions and patterns (`Catalog.Category.Fruit`).
- A name means, in this order: a local or a member, a declaration of your own
  module, a declaration of an imported module, a Qt type. So adding a public
  name to a library breaks no program that already uses that name.
- A name that two imported modules declare is an error where it is used; write
  the module in front.
- Imports are not passed on. If `Checkout` shows a `Catalog.Product` in a
  signature, its importer can use the value, and writes `import Catalog` to say
  `Product`.
- Modules cannot import each other in a cycle.

### Public and private

A top-level declaration is public unless it says `private`: `private fn`,
`private struct`, `private enum`, `private class`, `private object`,
`private let`. A private
one is visible to its module and to the tests of the module. `private` on a
member keeps its meaning: the declaring type only.

A public declaration cannot show a private type (a parameter, result, public
field or property, signal argument, enum payload, base type or generic
argument). The default of a parameter of a public function, and of a field of
a public struct, is evaluated where it is used, so it names only public things.

### What is different across modules

- **Overriding needs `@virtual`.** An `object` of another module can override a
  method only when the method is declared `@virtual`, or overrides a virtual of
  Qt, or is a method of an interface. Inside one module no mark is needed.
- **Replacing owned objects.** Using a borrowed object after a call that may
  have replaced it is an error here too, and the message names the call and the
  module. A library is checked without knowing its importers, so where it calls
  a function value, an interface method or a `@virtual` method, it has to
  assume the call may replace whatever its public functions and public fields
  can. What such a method returns may be owned by the importer, so a borrow of
  it ends at those calls too.
- **QML.** A struct or object of another module can be given to QML only when
  that module imports `Qt.Qml` or `Qt.Quick` itself. A library with `@qml`
  types calls `qt_add_qml_module` like an application, before the targets that
  use it.
- **A generic class** is checked where an instance is made, also in another
  module.

### Checking without building

CMake writes a manifest for each target with a module or `USES`, and lists them
in `cute_modules.txt` in the build directory. `cutec check --manifest <file>`
checks that target and what it uses. The language server finds
`cute_modules.txt` in a `build*` directory above the open file.

## Types

| Cute | C++ |
|------|-----|
| `Int` | `qint64` |
| `Int32` | `int` |
| `Float` | `double` |
| `Bool` | `bool` |
| `String` | `QString` |
| `[T]` | `QList<T>` |
| `[K: V]` | `QHash<K, V>` |
| `Set<T>` | `QSet<T>` |
| `T?` | `std::optional<T>` for values, nullable pointer for objects |
| `Result<T, E>` | `cute::Result<T, E>` |
| `fn(A, B) -> R`, `async fn(A) -> R`, `(fn())?` | `cute::Fn<R(A, B)>`, see Function values |
| `weak C?` of a class | `std::weak_ptr<C>`, read as `C?` |
| `owned T`, `child T`, `weak T?`, `T` | see ownership in `DESIGN.md` |

A `QSqlQuery` cannot be copied: Qt deprecates it, so Cute moves it. Naming a
local one where its value is needed (`let b = a`, `return q`, `Ok(q)`,
`if let q = maybe`, storing it in a field) gives it away, and the local cannot
be read afterwards. A local that a closure names, or that a `match` is looking
into, cannot give it away. A field or a parameter keeps its query: it can be
used and passed to a parameter, which only refers to it, but not returned or
stored elsewhere. A field may be a `QSqlQuery?`, used with `?.` or `!`, but
what `!` gives from it cannot be passed on, and a field cannot be a `Result`
that holds one. A list, set, map, `struct`, `enum` case, `prop`, signal,
constant, stored closure, function value, generic declaration and `async fn`
cannot hold or take one, since each would copy it.

`Int` is 64-bit because Qt 6 container sizes are `qsizetype`. Qt APIs taking
or returning `int` convert implicitly at the call boundary; `--checked` builds
assert the value fits. Unscoped Qt enums (`Qt.DisplayRole`) compare and match
against `Int`. `+ - * / %` between a Qt enum and an integer give an `Int`, so
model roles can be written `Qt.UserRole + 1`. Flags are combined with `|` and
masked with `&`, as in `Qt.AlignRight | Qt.AlignVCenter`; the result goes where
C++ takes the flags or an `int`. `+` on flags is refused.

### Objects in containers

A list, set, map or generic class of objects is checked at run time.

```
var items: [Item] = [a, b]       // reading a deleted element stops the program
var seen: [weak Item?] = [a]     // a deleted element reads null, keeps its place
let here: [Item] = seen.live()   // the objects that are still there
```

`for x in items` stops at a deleted element, also when the body does not use
`x`. `[T?]` behaves like `[weak T?]`, and the two convert into each other. Set
elements and map keys and values follow the same rules. `first()`, `last()`
and `takeFirst()` give null for a deleted element. `size`, `contains`,
`indexOf`, `==` and the removing methods never stop, and `removeAll(null)`
drops the deleted elements of a weak list. A list that borrows objects cannot
be a field; `[weak T?]`, `[owned T]` and `[child T]` can, and `[T?]` written
for a field is `[weak T?]`. A generic class with an object as type argument can
be a field where no field of the class, at any depth, has a value of that
parameter's type: `[fn(V)]` only names `V`. A list can hold function values,
not local closures.

Besides reading and `append`, `prepend`, `insert`, `removeAt`, `removeOne` and
`takeAt`, a list has `removeFirst()` and `removeLast()`, which stop the program
on an empty list as `[i]` does outside one, `value(i)` (null outside the
list), `replace(i, x)`,
`move(from, to)`, `swapItemsAt`, `sort(|a, b| ..)` in place and
`removeIf(|x| ..)`. A comparator or test that changes the list stops the
program.

### Lists and maps that own their objects

```
object Panel: QObject {
    var rows: [owned Row] = []          // deleted with the panel
    var byName: [String: owned Row] = [:]
    var labels: [child QLabel] = []     // children of the panel, in a list
}
var picked: [owned Row] = [Row("a"), Row("b")]
rows.append(picked.takeAt(0))           // moves from one list to the other
```

The list is the only owner of its elements. What goes in must be a new object,
an `owned` variable (which then only refers to the object) or what a removing
call gave. Everything read from the list is borrowed: `xs[i]`, `xs.first()`,
the variable of `for`. An owned list converts to `[T]`, a look at the elements
it had at that moment, wherever `[T]` is expected, and `map`, `filter` and
`sorted` give new lists. A `map` whose function makes new objects gives an
`[owned R]`.

| Call on `[owned T]` | Effect |
|---|---|
| `append(o)`, `prepend(o)`, `insert(i, o)` | moves `o` in |
| `append(other)` | moves every element of another owned list |
| `takeAt(i)`, `takeFirst()`, `takeLast()` | gives the element to the caller |
| `takeAll()` | gives the whole list to the caller |
| `removeAt(i)`, `removeFirst()`, `removeLast()`, `removeOne(x)`, `removeIf(..)`, `clear()`, `xs[i] = o` | delete |
| `replace(i, o)` | returns the old element, owned |
| `removeLater(i)` | `deleteLater()`, for an element that is running |
| `move`, `swapItemsAt`, `sort` | reorder |

An owned list is not copied: naming it where an `[owned T]` is expected moves
it, and a field's list is emptied with `takeAll()`. `let view = xs` borrows,
`let other: [owned T] = xs` moves.

`[K: owned T]` has `m[k]` (null when there is no such key), `insert(k, o)` and
`m[k] = o` (delete the old value), `remove(k)` (deletes), `take(k)` (gives the
object), `clear`, `contains`, `keys`, `values` and `size`.

The elements of `[child T]` and `[K: child T]` have the object that holds the
field as their parent. Only that object adds to them, with objects made with
`parent: self`; anyone may read and remove. Removing only forgets: Qt still
owns the child. `takeAll` does not exist.

The list is changed first and the object deleted afterwards, so a `deinit` may
read or change the list. `for` goes over the elements the list had when the
loop started and skips those that were deleted since. When a list dies, its
elements are deleted last first. An element that removes itself from the list
with `removeOne` or `removeAt` is deleted at once, and its next use of `self`
stops the program: use `removeLater` when it has more to do.

The same holds for every method: after it has deleted the object it runs on,
directly or through a handler or closure that it ran, using `self`, a field or
a method of it stops the program. The same goes for a call whose arguments
delete the object it is made on, as in `item?.show(clearAll())`; an instance of
a `class` is kept alive until such a call returns.

A new object that a statement does not store, as in `let n = load().name`, is
deleted at the end of that statement. One made in the header of a `for`, `if let`
or `match` lives until the end of it.

When an object is deleted, its `deinit` runs, then what its lists and `owned`
fields hold is deleted, all while every field is still there, also those of a
derived class. The `deinit` of a base class follows that of the derived class,
and an overridable method that it calls is still the derived one when the base
class has something to delete.

A parameter of a Qt virtual that Qt gives away can be declared `owned` in the
override, and Qt calls that take or return objects in a list do the same with
owned lists:

```
override fn addItem(item: owned QLayoutItem) { items.append(item) }
model.appendRow(row)                    // `row: [owned QStandardItem]` is moved
let back = model.takeRow(0)             // an owned list
```

A `class` or `object` can have these fields. A `struct`, a `prop`, a signal
parameter, a type argument, a set and a list inside a list cannot own objects.
`examples/14-flow-layout` is a layout that owns its items.

### Items that are not QObjects

`w.item(0)`, `tree.topLevelItem(0)`, `table.item(r, c)`, `scene.addRect(..)`,
`layout.itemAt(i)` and their like return an object that its receiver owns.

A call that can leave an item with no owner gives the item back as `owned`:
`scene.removeItem(i)`, `i.setParentItem(p)`, `i.setGroup(g)`,
`group.removeFromGroup(i)`, `treeItem.removeChild(c)` and
`layout.removeItem(i)`. The result is null when the item still has an owner, or
had none to begin with (for `removeItem`, when it was not in this scene). A
result that is not stored deletes the item at the end of the statement, so
`a.removeItem(x)` followed by `b.addItem(x)` stops the program; write
`b.addItem(x)`, which moves it, or `b.addItem(a.removeItem(x)!)`. Where the
name itself was passed to `removeItem` or `removeChild`, using it afterwards is
an error. These calls, `addToGroup` and `createItemGroup` cannot be used as
function values. An item that is put under an item of another scene leaves its
own scene first.

Using it after the receiver is deleted, or after `clear()`, stops the program,
and a nullable reference reads null. An item that is taken out or added
elsewhere goes with its new owner from then on, with the items under it: a
`clear()` or the deletion of that owner is noticed in the same way. `removeRow`, `removeColumn`,
`setRowCount`, `setColumnCount`, `setItem` over an item, `clearContents` and
`removeWidget` delete items: using one of those stops the program, and the ones
that stay work as before. `delete` in C++ and what Qt deletes on its own are
not noticed; `DESIGN.md` lists the other limits.

```
var first: QListWidgetItem? = w.item(0)
w.clear()
print("{first == null}")     // true
```

A function may pass an object that it only borrows to a Qt call that takes it
over, such as `model.appendRow(item)` with `item: QStandardItem` as a
parameter. Whoever held the object as `owned`, in a variable, a field or a
list, then deletes nothing: Qt does.

### Classes over items

An `object` may derive from a Qt class that is not a QObject and whose owners
are known: `QGraphicsItem` and its shape, pixmap, text and group classes,
`QLayoutItem`, `QSpacerItem`, `QListWidgetItem`, `QTreeWidgetItem`,
`QTableWidgetItem`, `QStandardItem`, `QTextBlockUserData` and `QUndoCommand`.

```
object Row: QListWidgetItem {
    var id: Int = 0
    init(label: String, id: Int) {
        super.init(label)
        self.id = id
    }
    deinit { print("gone {id}") }
}
```

`deinit` runs whoever deletes the object: the program, a `clear()`, the deletion
of the list, or `QUndoStack.push` dropping a command. `weak Row?` reads null
afterwards, and using a `Row` reference then stops the program. `as?` casts to
the class from a reference of the Qt type. Such a class is not a QObject: it has
no `signal`, `prop`, `slot`, `on` handler, tree or `async fn` (use a
function-typed field), and no member may have the name of one of the Qt base.
`QRunnable` cannot be a base. `weak` stays refused for Qt's own item types. For
signals and an item together, derive from `QGraphicsObject`; it gains the same
ownership rules.

```
object Dot: QGraphicsItem {
    override fn boundingRect() -> QRectF { QRectF(0.0, 0.0, 4.0, 4.0) }
    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {
        painter.drawEllipse(boundingRect())
    }
}
```

Where Qt passes `const T *`, an override takes `T` and gets a copy. An item
that removes itself in its own event handler is deleted when the handler has
returned. A `paint` method that removes an item, and a `clear()` from the
handler of an item that it would delete, stop the program. In an item class a
`child` field may hold an item made with `parent: self`.

An item removed while any method of an item runs is deleted when the event loop
runs next, because Qt may go on to use it. These stop the program too: giving
a command, a layout item, a header item or a cell that already has a place to a
second one, and a `deinit` that adds to or removes from the list, table, tree
or stack that is deleting its item.

## Declarations

```
import Qt.Widgets                       // makes bindings/qt6/QtWidgets.qapi visible

let name: T = value                     // a constant; `private let` as for `private fn`

fn name(a: T, b: U = default) -> R { ... }
async fn name() -> R { ... }

struct Name { field: T  fn method() -> R { ... } }
enum Name { Case, Case(field: T, ...) }
class Name<T> { var field: T  init(...) { ... }  fn m() { ... } }   // ref-counted

object Name: QBase {
    prop p: T = initial                 // Q_PROPERTY with pChanged signal
    var f: T = initial                  // plain field, no signal
    owned var o: QThing? = null         // object fields need owned/child/weak
    weak var w: QThing? = null
    child var c: QThing                 // assigned in init from Thing(parent: self)
    signal s(a: T)
    init(...) { ... }                   // default: init(@parent parent: QBase? = null)
    deinit { ... }
    fn m() { ... }
    override fn virtualFromBase() { ... }
    @invokable fn callableFromQml() { ... }
    slot fn s2() { ... }
    on s(a) { ... }                     // handler for own signal
    on child.sig(x) { ... }
    on list.selectionModel()!.currentRowChanged(now, before) { ... }
    tree { ... }
}
```

A constant is a value without objects: numbers, strings, lists, maps, sets,
structs, enums and Qt value types such as `QColor`. It cannot hold a QObject, a
class instance or a function. Its type is always written. The value may call
functions and name other constants, of this file or another, in any order; it
is computed the first time the constant is read. A constant that needs itself,
directly or through a function, is an error. The check follows names, so it can
also refuse a function that only looks as if it led back. A constant cannot be
assigned or changed (`var copy = names` makes a copy that can), and it cannot
be a `match` pattern. There are no top-level variables.

```cute
let title: String = "Ledger"
let columns: [String] = ["Date", "Payee", "Amount"]
private let width: Int = columns.size() * 120

fn main() {
    print("{title} {width}")
}
```

Members are public by default; `private` restricts to the declaring type.
Children named with `as` in a tree are readable from outside, not
reassignable.

### Initialisation

- A method cannot set a field for `init`: the compiler does not follow the call,
  and no method of the type can be called while a field is unset. A `child`
  field that a helper fills is declared nullable:

  ```cute
  object Window: QMainWindow {
      child var open: QAction?
      init() { actions() }
      fn actions() { open = QAction("Open", parent: self) }
  }
  ```

- A field whose type has no zero value (a class, a struct, an enum, a `Result`,
  an object) and no default must be set by `init` on every path. Until then it
  cannot be read, and methods of the type's own cannot be called.
- A constructor starts with the field defaults and the constant properties of
  the `tree`, then runs `init`, then starts the bindings and handlers.
- `super.init(args)`, as the first statement of an object's `init`, passes
  arguments to the base type. It is required when the base type cannot be
  created without arguments. The parent is passed on by itself. The arguments
  can use the parameters of `init`, not `self`.
- An object without `init` takes a parent, of each type that a constructor of
  its Qt base takes alone. A highlighter takes a `QTextDocument`, which it then
  highlights, or any other `QObject`, which only owns it. Where no constructor
  of the base takes the parent alone, as for `QItemSelectionModel` or
  `QTimeLine`, the parent is set after the base is built. Nothing derives from a
  class that only Qt makes, such as `QClipboard`.
- `setUserData` of a `QTextBlock`, and `setCurrentBlockUserData`, take a new
  object: the block deletes what it keeps, so two cannot share one.

### What QML can use

In a program that runs QML, the properties, signals and `@invokable` methods of
the objects QML can reach, and the structs in them, may use:

- `Int` and the other numbers, `Bool`, `String`, Qt enums and enums without
  values;
- Qt value types such as `QPoint`, `QColor`, `QDate`, `QUrl`, `QVariant`,
  `QImage` or `QKeySequence`: every bound `struct` that QML can create. QML can
  pass along the ones it cannot look into. Views such as `QStringView` are
  refused, because QML could keep one longer than the text it points at;
- QObjects, structs, and lists of the above. The public fields of a struct can
  be read from QML. Such a field cannot have a name that C++ has taken, such as
  `int`, `main`, `std` or `errno`;
- `T?` of a value, which QML sees as the value or `null`, and `[String: V]`,
  which it sees as an object: as properties, struct fields, parameters and
  results of methods and slots, and signal arguments;
- `Set<T>` only as a result or a signal argument: an array that QML passes
  arrives as an empty set.

Anything else is an error, because QML could not read it, and the message says
what to write instead: enums with values, maps with other keys, lists of
nullable values, `Result`, `owned` and `weak` parameters. A slot's result
follows the same rules. `@invokable async fn` is an error: QML cannot wait for
it, so report the outcome with a signal.

A method that replaces a method of Qt keeps Qt's signature, so it cannot take
or return a nullable value or a map.

QML can reach the `@qml` objects, the objects with `@invokable` methods, and the
objects that their properties, signals and methods name. An object that derives
from one of these is part of the interface too, because a method declared to
return the base can return it. Nobody asked for such a subclass by name, so a
member of it that QML cannot use is not an error: a property keeps its C++ type,
which QML cannot read, a slot keeps its C++ parameters, and a signal has the one
form. The rest of the subclass works as usual. Name the subclass in the
interface, or make one of its methods `@invokable`, to have every member
checked.

### What QML may pass to a method

A value that does not fit its parameter is a JavaScript error that names the
method and the parameter, and the method does not run:

```
cute: Backend.count: parameter `words` cannot take this array
```

This holds for `@invokable` methods and their numbers, `Bool`, `String`, enum,
struct, list, map and nullable parameters. A list parameter also takes
a list property of QML, such as `children`. Numbers are not rounded or cut off:
`1.5` is not an `Int`, and `300` is not an `Int8`. `null` is not `0` or `""`.
Strings that read as numbers are accepted for numbers, and numbers and URLs for
`String`. A `Float32` does not take a finite number outside its range, which
would become infinity.

An enum of the program takes the numbers of its cases only, so `7`, `-1` and
`1.5` are errors for an enum with three cases, and so is `true`. An enum of Qt
takes any whole number that its C++ type can hold, because Qt leaves many of
them open (`Qt.UserRole + 1`); a `QFlags` type such as `Qt.Alignment` takes any
whole 32-bit number, so combined flags work.

A write from QML to a property or a struct field that holds an enum of the
program is checked the same way. A value that does not fit is not stored, and a
warning names the property: `cute: Backend.kind cannot be set to this number`.

Parameters of QObject and Qt value types are checked by QML itself,
whose error does not name the method. A `null` object for a parameter that is
not nullable stops the program with a message that names the method or signal,
the parameter and the line. That holds for `@invokable` methods, for slots of
objects QML can reach, and for signals QML emits, whose Cute handlers then do
not run.

A slot that is not `@invokable` has checked enums of the program, lists, maps
and nullable values. Its other parameters keep their C++ types, which C++ signals connect to, so
QML converts to them as JavaScript does (`"a"` arrives as `0`).

Elements of a list are converted by `QVariant`, not by the QML engine: pass
`Qt.point(1, 2)` for a `[QPoint]`, not `{ x: 1, y: 2 }`.

### What the generated C++ looks like

For a method that needs converting, the Cute code is the C++ method
`cute_do_name`, and `name` is a method that takes `QVariant`s, converts them
and calls it. A signal with a nullable, map or enum argument is two signals:
`cute_sig_name` with the typed values, which `on`, `.connect` and `await` use,
and `name`, which QML handles. It takes a `QVariant` for each argument that
QML would otherwise convert without checking: numbers, `Bool`, `String`,
enums, structs, lists, maps and nullable values. Emitting it from Cute emits
both, the one for QML first. QML can emit it too: every such value is checked
as for a method, converted and passed on to the Cute handlers. When one does
not fit, that is a JavaScript error, the Cute handlers do not run, and QML
handlers, which get what was emitted, do. A signal without a nullable, map or
enum argument has one form, and QML converts what it emits as JavaScript does.
Objects that QML cannot reach are not changed.

A handler may emit the signal it is handling, from Cute or from QML. Each
emission reaches each handler once, with its own values, and the inner one is
delivered in full before the outer one goes on. The handlers that QML declares
(`onName:` and `Connections`) run first, as for every Qt signal, so they do not
yet see what the Cute handlers of that emission change. So a Cute handler may delete the
object that emits: they have run by then, and as with any Qt signal the
handlers that have not run yet are not called. The one thing Qt does not allow
is deleting an object while one of its declared QML handlers is running, which
happens when such a handler emits again and a Cute handler of the inner
emission deletes the object. Qt stops the program with "destroyed while one of
its QML signal handlers is in progress".

A `@qml` object can be created from QML when its `init` can be called without
arguments, and gets the defaults then. Otherwise it is uncreatable there, and
methods can still hand it to QML.

### Async functions

- An `async fn` of an `object`, or one with a borrowed QObject parameter, stops
  for good at an `await` when that object has been deleted in the meantime: the
  code after the `await` does not run, and neither does a caller that awaits it.
  Their local variables are destroyed then, so a `deinit` of an object they
  held runs.
- An `async fn` of a `class` keeps its object alive while it runs.
- A `struct` cannot have an `async fn`, and an `async fn` cannot borrow a list of
  objects or an object that is not a QObject.
- `await obj.signal` sees only an emission that happens after the `await` has
  started. A method that emits before it returns is therefore missed, and the
  wait never ends. Emit from the event loop:

  ```cute
  object Job: QObject {
      signal done()
      fn start() {
          QTimer.singleShot(0, self, || done())   // not `done()` here
      }
  }

  async fn main() {
      let job = Job()
      job.start()
      await job.done
      print("done")
  }
  ```

## Generics

```
fn first<T>(xs: [T]) -> T? { xs.first() }
fn largest<T: Comparable>(xs: [T]) -> T? { ... }
fn describe<K: Hashable + Printable, V>(m: [K: V]) -> String { ... }
class Cache<K, V> { var items: [K: V] = [:] ... }

largest([3, 9, 4])              // T is Int, taken from the argument
let none = empty<String>()      // written out: all parameters or none
let names: [String] = empty()   // taken from the type the result must have
```

A function of the program, also a `test fn`, can have type parameters. A
method, `main`, an `extern` function, a struct and an `object` cannot. The name
of a type parameter starts with a capital letter and is not the name of a type.
A parameter of the function cannot have the same name.

**Type arguments.** The compiler takes them from the arguments that are not
closures, then from the result of each closure whose parameter types are known
by then (one closure may supply what the next one takes), then from the type
that the result must have, after which the closures are tried again. So
`convert([1, 2], |x| "{x}")` finds that the result is a `String`. An owned
object counts as borrowed, `Int32` and the other sized numbers as `Int`,
`Float32` as `Float`, and `[]` and `null` say nothing. Two arguments that
disagree are an error, unless one type converts to the other without changing
the value: `T` to `T?`, or a class to its base. Before the name of a function,
`<` must sit on the name and the matching `>` must be followed by `(`, so `f(a
< b, c > (d))` stays two comparisons. `await` passes the expected type on, so
`let names: [String] = await load()` works like the call without `await`.

**Constraints.** Without one, a `T` can only be passed on, returned and kept in
variables, lists, map values, `Result` and generic classes.

| Constraint | Allows | Types that have it |
|------------|--------|--------------------|
| `Equatable` | `==`, `!=`, `contains`, `indexOf`, `removeAll` and the other list methods that compare | every type that `==` works on |
| `Comparable`, includes `Equatable` | `<` `<=` `>` `>=`, `sorted()`, `min`, `max` | numbers, `String`, ordered Qt types such as `QDate` |
| `Hashable`, includes `Equatable` | `Set<T>`, map keys | every type that can be a map key |
| `Printable` | `"{x}"` | numbers, `Bool`, `String` |

An interface is also a constraint, see Interfaces.
There are no other constraints, a type of the program cannot declare that it is
`Comparable` or `Printable`, and arithmetic on `T` is an error. The body of a
function is checked once, with `T` unknown: an error names the line in the body
and the missing constraint. A call is checked against the constraints.

**Classes** take no constraints. The compiler finds what each member does with
a parameter (compares, orders, puts it into a string, uses it as a key) and
checks that where an instance is made, for the members that the program uses:

```
let s = Show(Q(3))   // error: `Show<Q>` needs `Q` to be `Printable`,
print(s.text())      //        because `Show.text` puts `v` into a string
```

A generic function that uses a class with its own `T` needs the matching
constraint. A parameter that a class uses as a key in a field or a body must be
hashable in every instance.

**What `T` can be.** Any type that a variable can have, except `Unit`, a
closure, an owned object and a list or map that owns objects; `owned T` cannot
be written. An object given as `T` is borrowed and checked at run time, as in a
list, and a generic function takes an `[owned N]` as the `[N]` it can be read
as. When `T` is nullable,
such as `Int?`, `T?` is the same type, so a null `T` and "no value" cannot be
told apart, and `!` stops on either.

An `async` generic function cannot be given an object that is not a QObject, or
a list or generic class that holds objects: it could be deleted while the
function waits. A function that keeps a `T` in a connected closure has the same
limit.

A default value is written into every call. It cannot name a type parameter and
must fit every `T`, as `null` fits `T?` and `[]` fits `[T]`. A function cannot
call itself, directly or through others, with a larger type (`[T]` for `T`).

## Interfaces

```
interface Store {
    fn add(item: String)
    fn count() -> Int
    fn summary() -> String { "{count()} items" }     // default method
    prop name: String                                // read-only requirement
}

class MemoryStore: Store {
    var name: String = "memory"                      // a field meets a prop
    var items: [String] = []
    fn add(item: String) { items.append(item) }
    fn count() -> Int { items.size() }
}

object SqlStore: QObject, Store { ... }              // the Qt base comes first
struct Fixed: Store2 { ... }
```

`interface` is a word only where a declaration can start, so existing names keep
working. An interface has methods, `prop` requirements and signals. It has no
fields, takes no type parameters, extends nothing and cannot be `extern`.

**Conformance** is declared after `:`, never guessed. A `class` or `struct`
lists only interfaces. An `object` names its Qt or Cute base first, which is
required, and then any number of interfaces. Every member without a body must be
present with the same parameter types, result and `@stored`, also one that the
base of an object declares. A private member does not count. A method with a
body is a default: a type that does not write the method gets it, and a type
that writes it replaces it, without `override`. A subclass of a conforming
object conforms too; to replace a method there, write `override fn`.

A `prop` requirement is met by a property or a field of that name and type, and
is read-only through the interface. A default method can only use the members of
its interface, by name or through `self.`; it cannot pass `self` on or use it in
a stored closure. A `struct` cannot be changed through an interface, so a method
of a struct that changes `self` cannot meet a requirement. Two interfaces of one
type cannot ask for one name with different types, and when both have a default
of that name the type writes the method.

**`async` methods.** `async fn get(path: String) -> String` is a requirement,
or with a body a default, and is called with `await` through an interface
value, a `T: Iface` value or the conforming type itself. A nullable value is
written `await client?.get(path)`, which gives null and waits for nothing when
there is no client. A type meets the requirement with an `async fn`, or with a
plain `fn` whose result is then there at once, as a fake in a test wants it. A
plain requirement cannot be met by an `async fn`. A struct can only write a
plain `fn`, so it cannot take an `async` default. Parameters and results follow
the rules of `async fn`. While `await value.get(path)` waits, the value keeps
an instance, or an object it took over, alive. A task kept in a variable
(`let t = value.get(path)`) does not: if the last owner of an object goes
before it is done, it never finishes, as for any object whose `async fn` is
deleted under it.

**As a constraint**, `fn run<T: Store>(s: T)` works for every conforming type,
structs included, and the calls are resolved when compiled. `T: Store +
Printable` asks for both.

**As a type**, `Store` and `Store?` are values that can be kept in locals,
fields, lists and maps, passed and returned; `[Store]` is a list of them, also
as a field. A `class` instance and an `object` can be put in, a `struct` cannot.
What holding one means depends on what was put in:

| Put in | The value | Lifetime |
|--------|-----------|----------|
| a `class` instance | shares it | the instance lives as long as the value |
| a new object with no owner, `Service(SqlStore())` | takes it over | deleted with the last copy, unless it got a parent meanwhile |
| a named object (a variable, field, borrowed reference, `self`) | borrows it | its owner deletes it as before; then a call stops with a message and a `Store?` reads `null` |

```
let db = SqlStore()
let s = Service(db)          // borrows: `db` keeps ownership
let t = Service(SqlStore())  // takes over: deleted with `t`'s last copy
```

A value that borrowed from a named object may be kept in a field, because every
call through it checks the object. Replacing or clearing the owner is therefore
no compile error. Where a failure is certain the compiler still reports it:
returning, or keeping in an outer scope, a value that refers to an object which
dies with the current scope. A call through the value keeps what it works on
alive until it returns, also when the last copy goes away meanwhile. A stored
closure and a connected one may capture an interface value; they get a copy.

**Signals.** Only an `object` can conform to an interface with a `signal`.
`on feed.updated(n) { }`, `on feed.updated in context`, and `.connect` with a
closure or function work through the value; the context is `self` in a method of
an object and the sender elsewhere, and the connection ends when either is
destroyed. They work the same on a value of a `T: Iface`. A handler that names
the value it is connected to does not keep the object alive. Only that name is
treated so: a handler that reaches the same object by another one (a copy of the
value, or the struct that holds it) keeps it as any closure would, so an object
taken over by that value is then never deleted. A function value made from it (`feed.poke` passed to `connect`)
does, as any stored closure keeps what it holds. Only the object emits: neither
a holder of the value nor a default method can. `await value.updated` and
`Test.spy(value.updated)` work as on the object. The wait keeps an object that
the value took over until it emits, and if that was the last copy the object is
deleted as soon as the waiting code lets go, which is inside its `emit`: it
must not use `self` afterwards, or it stops with a message. A signal of an
interface cannot carry objects in a container.

**Qt and QML.** An object that derives from a Qt class cannot have a required
member of the same name as one of that class (`Panel.update` with
`object Panel: QWidget, Panely`), unless the Qt member is a virtual method of the
same signature, which then meets the requirement (`fn sizeHint() -> QSize`,
`fn event(e: QEvent) -> Bool`) and can be replaced with `override`. A Qt class
itself conforms to nothing; declare an object built on it. An interface type
cannot appear in a property, signal or `@invokable` that QML sees. QML uses a
conforming object by its own members: `@invokable` methods, properties and
signals. It does not see a default method. A widget binding cannot read an
interface property, which has no notify signal.

`==` compares identity, also between an interface value and an object or
instance. Interface values have no hash and no order, there is no downcast, and
`weak Store?` cannot be written. Class instances can form a cycle through
interface fields, as through class fields, and such a cycle leaks; so does an
object that a value takes over and that holds that value again.

## Statements and expressions

- A `let` and a parameter cannot be reassigned, and a value they hold (struct,
  list, map) cannot be changed in place. An object behind a `let` can: the name
  is fixed, the object is not.
- `let x = e`, `var x: T = e`, `x = e`, `x += e` (on a `prop`, this calls the
  setter, which emits the change signal when the value differs).
- `if c { } else if c { } else { }`, `if let x = optional { }`.
- `for x in iterable { }`, `for i in a..b` (exclusive), `a..=b` (inclusive),
  `while c { }`. A map is iterated through `.keys()` or `.values()`, a
  `QJsonObject` through `.keys()`; a `QJsonArray` gives its `QJsonValue`s. `break`, `continue`, `return e`.
- `while let x = optional { }` evaluates `optional` before every round, binds the
  value to `x` and ends when it is `null`.
- Blocks are expressions: the last expression without a trailing statement is
  the value. `if` and `match` are expressions.
- `match e { ... }` with one `Pattern => expr` per line. Patterns: literals, enum cases
  with bindings (`Rect(w, h)`), nested (`Err(ConfigError.Missing(p))`), `_`.
  Must be exhaustive, and an arm that an earlier one covers is an error.
- Construction: `Type(args)`. Named arguments matching `init` parameters go to
  `init`; other named arguments must name writable properties and are set
  after construction (`Node(name: "a", parent: root)`).
- Optional access: `a?.b`, `a ?? b`, force unwrap `a!` (aborts with a message
  when null). `?.` covers the one member or call after it, so a longer chain
  writes it at every step: `a?.name?.size()`. A call through `?.` that changes a
  value (`config?.paths?.append(p)`, `byName["x"]?.append(1)`) changes it where it
  is, so it needs a `var` or a field, and does nothing when a step finds nothing.
  Its arguments are not computed then. A change whose only trace would be in a
  temporary is an error: `list().append(x)`, a statement such as
  `list().removeOne(x)`, or a setter of a Qt value that a method returned
  (`item.font().setBold(true)`: take the font, change it and set it back).
- Errors: `Ok(v)`, `Err(e)`, `e?` (return the `Err` early), `e else { v }`. A
  `Result<Unit, E>` is made with `Ok()` or `Err(e)`, and matched with `Ok()` or
  `Ok(_)`. `r.isOk()` and `r.isErr()` ask which one it is; `!` does not unwrap
  a `Result`.
- `a == b` and `a != b` work on two results when both the `Ok` and the `Err`
  type can be compared; a `Unit` value always can. An `Ok(..)` or `Err(..)` on
  one side takes its type from the other, as in `r == Ok(6)`, and so does a list
  or map literal that starts with one, as in `list == [Ok(1)]`. Two of them
  cannot be compared with each other. Where a `Result<T, E>?` is expected, such
  as in the body of a function that returns one, `Ok(..)` and `Err(..)` make the
  `Result<T, E>`. Two results are equal when both are `Ok`
  with equal values or both are `Err` with equal errors. Objects, also owned
  ones, are equal when they are the same object. An `Ok(..)` or `Err(..)`
  cannot stand for a value that the result owns: use `match` for that.
- Closures: `|a, b| expr` or `|a| { stmts }`. See Function values.
- `x as? Editor` is `qobject_cast`: the object `x` as an `Editor`, or `null`
  when it is not one (or `x` is `null`). `x` is a QObject and `Editor` a
  subclass of its type; the result has type `Editor?` and is borrowed from the
  same owner as `x`. To reach a member at once, write `(x as? Editor)?.path`.

  ```cute
  if let editor = tabs.widget(i) as? Editor {
      print(editor.path)
  }
  ```

- `super.method(args)` in an override calls the base class.
- A method of an object or a class may change it, so there is nothing to
  declare. That holds too for an override of a function that is `const` in C++,
  such as `data`, `rowCount` or `sizeHint`: it may call any method and fill a
  cache. A method of a `struct` changes the value when it assigns to a field,
  changes a field through a method, or calls such a method of its own. Only the
  other methods can be called on a `let`.
- A method that changes a struct works on the list element, map entry or field it
  is called on. When the method can change something outside its own struct (it
  writes through an object or class, calls a function value, emits a signal, or
  calls something that does), it works on a copy, which is put back into the same
  index, key or field of the same object when it returns. A program that reads the element meanwhile
  sees the value from before the call, and a change it makes to that element
  meanwhile is replaced by the method's result. If the index, key or object is
  gone by then, the program stops.
- `Int` arithmetic wraps around on overflow.
- There are no bit operators on `Int` (`|` and `&` are for Qt flags), no `<<`
  and no `>>`: use `*`, `/` and `%`. Text is repeated with `repeated` and padded
  with `rightJustified`:

  ```cute
  fn main() {
      print("-".repeated(10))                              // ----------
      let day = 7
      print("{day}".rightJustified(2, QChar(48, 0)))       // 07
      let bits = 6
      print("{(bits / 2) % 2 == 1}")                       // true: bit 1 is set
  }
  ```

- `String.replace` changes the string it is called on and returns nothing, so
  it needs a `var` and cannot be chained:

  ```cute
  fn main() {
      var path = "a\\b"
      path.replace("\\", "/")
      print(path)          // a/b
  }
  ```

- A field of a struct inside a container is changed in place, through `var`
  variables, fields and props (a prop emits its change signal). A list element
  is `xs[i].done = true`, also nested as in `groups[0].items[0].done = true`. A
  map value may be missing, so it takes `!`, which stops the program when it is:

  ```cute
  struct Item {
      done: Bool = false
  }

  fn main() {
      var items = [Item()]
      items[0].done = true
      var named: [String: Item] = ["a": Item()]
      named["a"]!.done = true
      print("{items[0].done} {named["a"]!.done}")     // true true
  }
  ```

- `Float` does not turn into `Int` by itself: `Int(x)` cuts off the fraction,
  and `Float(n)` goes the other way.
- `a!.b = v` and `m[k]!.b = v` change the value in place.
- Operands and arguments are evaluated left to right. The generated C++ stores
  intermediate values where C++ would leave the order open.
- `a[i]` outside a list, `a!` on null and an integer division by zero end the
  program with a message. The one for `a!` names the `.cute` line.
- `await e` inside `async fn`; `await obj.signal` waits for one emission.
  An `async` call kept in a variable (`let t = load()`) can be awaited once.
- In a program with `async fn main`, the generated `main` creates the
  application before the body runs: a `QApplication` if the program constructs
  one anywhere, else a `QGuiApplication` or a `QCoreApplication`.
  `QApplication(args)` in such a program is that object, not a second one, and
  `app.exec()` works before and after an `await`. The program ends when `main`
  ends or when the application quits while `main` waits. A class derived from an
  application class cannot be constructed there.
- What an `async fn` returns is a copy of what it names, as in a plain `fn`: a
  field, a list element or a captured variable keeps its value. A local that
  ends with the function may be moved, and an `owned` value is moved.
- Operator precedence, high to low: postfix (`.` `()` `[]` `?` `!` `?.` `as?`),
  unary (`-` `!`), `* / %`, `+ -`, `..` `..=`, `< <= > >=`, `== !=`, `&&`,
  `||`, `??`, `|` (flags), assignment.

## Function values

```
fn(Int, String) -> Bool        // two parameters, Bool result
fn()                           // no parameters, no result
fn(Int) -> Int?                // the result is nullable
(fn(Int) -> Int)?              // the function value is nullable
async fn(String) -> Int        // calling it gives something to `await`
fn() -> owned QWidget          // a factory
[fn(Int) -> Int]               // list
[String: fn()]                 // map
```

`->` groups to the right. The parameters of a function type have no names,
defaults or attributes, and cannot be `owned`.

A closure is local or stored, and the place it goes to decides which.

```
let add = |x: Int| x + total          // local: no type is written
let keep: fn(Int) -> Int = |x| x + k  // stored: the type is written
```

A local closure refers to the variables around it, and may change a `var`. It
cannot be kept. A closure given to a parameter of function type is local too,
unless the parameter is `@stored`:

```
fn twice(f: fn(Int) -> Int, x: Int) -> Int { f(f(x)) }   // only calls `f`
fn setClick(@stored f: fn()) { onClick = f }             // keeps `f`
```

A parameter without `@stored` can be called, or passed to another such
parameter. Every function parameter of an `async fn` must be `@stored`, because
the function may run after its caller has moved on.

A stored closure is one that goes into a variable or field with a function
type, a list, map or struct, a `return`, or a `@stored` parameter. It holds its
own copy of what it uses, taken when it is made:

| It uses | It holds | When the object is gone at a call |
|---------|----------|-----------------------------------|
| a number, `String`, struct, enum, list, map, set | a copy; a later change of the original is not seen | |
| a `var` local | error: copy it into a `let` first | |
| an instance of a `class` | the instance, which it keeps alive | |
| a `weak C?` of a class | a weak reference | reads as null |
| `self` of an `object` | a checked reference | stops with a message |
| `self` of a `class` | a weak reference | stops with a message |
| `self` of a `struct` | error: copy what is needed into a `let` | |
| a borrowed or `owned` object | a checked reference; ownership stays where it was | stops with a message |
| a nullable or `weak` object | a weak reference | reads as null |
| an object of a type that Qt creates itself and that is not a QObject, such as `QListWidgetItem` | error | |
| a function value | a copy | by its own rules |
| a local closure | error | |

A stored closure never owns an object, and never keeps `self` alive. To keep a
class instance alive on purpose, name it first: `let me = self`, then use `me`.
`self` of a class cannot be used in `init`, `deinit` or a field default.

`let w: weak C? = x` makes a weak reference to an instance of a class. It works
for locals, parameters and fields, not inside lists or other containers. A
stored closure that keeps `x` and is then put into a field of `x`, or given to a
`@stored` parameter of a method of `x`, would keep it alive forever, which is an
error. A method is let off when it only calls the parameter (an `async fn` has
to mark such a parameter `@stored` too): it calls it, compares it with `null`,
binds it with `if let`, or passes it on to a function or a method of `self` that
does no more. Any other use counts as keeping it.

The same is an error through another name of the instance (`let b = a`,
`let me = self`) and for instances whose closures hold each other, when the
assignments are in one function and nothing in the module gives any of those
fields another value. Setting the field to `null` in the closure or elsewhere
says that the cycle ends, and allows it. Other cycles (through a list, a method
that stores its parameter, several functions, or fields that are no closures)
leak; a `--checked` build names what is left at exit.

A closure takes the types of its parameters, its result, and whether it is
`async` from the expected type. `return` returns from the closure. `?` works
when the result is a `Result`, `await` when the type is `async fn`. `assert`
cannot be in a stored closure.

The name of a function or method is a value where a function type is expected,
and after `let f = name` when there is one version of it: `square`,
`repo.save`, `self.refresh`. `repo.save` holds `repo` as `|x| repo.save(x)`
would. Default arguments are not part of the value. For an overloaded Qt method
the expected type picks the version. A `test fn` cannot be used as a value.
A generic function is a value where the expected function type says what all
its type arguments are: `let f: fn(Int) -> [Int] = twice`, `xs.map(id)`.

A value in a field, list or map is called like a function: `self.onPick(3)`,
`onPick(3)`, `ops["sq"]!(7)`. `x.name(...)` looks for a method first. A
nullable one needs `if let f = onPick { f(3) }` or `!`. A callback may clear or
replace the field that holds it while it runs. Function values cannot be
compared, hashed, or used as set elements or map keys. A `prop` or a signal
cannot carry one, and QML cannot use one.

## Connections

- A handler or binding of an object never runs once that object's own fields are
  being destroyed. `on destroyed` for `self` is therefore an error; use `deinit`.
- In a method of a `class` or `struct`, a handler cannot use `self`: nothing would
  disconnect it when `self` goes away.
- `on sig { }` and `on sig(a, b) { }` inside an object: context is `self`.
- `on obj.sig { }` in a free function: context is `obj`.
- `on obj.sig in ctx { }`: context is `ctx`.
- A connection closure captures plain values by copy. Mutable locals cannot be
  captured. The sender and the context are captured as they are: Qt drops the
  connection when either dies. Any other object, borrowed or `owned`, is held as
  a stored closure holds it (see the table in Function values): using it after
  it was deleted stops the program with a message, a nullable or `weak` one
  reads null, and ownership stays where it was. So an object that is not a
  QObject and that Qt creates itself cannot be captured. `self` follows its own
  rules below.
- A connection closure may use a local closure only if that closure refers to
  nothing around it: no locals, parameters, `self` or other local closures that
  do. Otherwise write its body in the handler or use a function.
- `obj.sig.connect(closure)` returns a `Connection`; `link.disconnect()` ends
  it and returns whether it was still connected.
- `connect` also takes a function value or the name of a function. It may take
  fewer parameters than the signal sends. It cannot be `async`. What it
  captured was fixed when it was made and is checked at each call. The context
  is `self` in a method of an object and the sender elsewhere.
- `QTimer.singleShot(ms, context, closure)` calls the closure once, after `ms`
  milliseconds, unless `context`, a QObject, has been deleted by then:
  `QTimer.singleShot(10, self, || print("late"))`. The closure is a stored one
  (see Function values). It is an argument like any other: Cute has no syntax
  for a block after the parentheses.

## Trees

```
tree {
    Type as name {                      // `as name` creates a child field
        prop: expr                      // binding, re-evaluated on dependency change
        on sig(args) { ... }
        NestedType { ... }              // attached to the enclosing object
    }
}
```

A binding is re-evaluated when a `prop` it reads changes, so the path to the
`prop` has to keep naming the same object. A `child` field and an `owned let`
field that is not nullable do, at every step of a longer path such as
`app.store.remaining`, also when `init` sets the field: bindings start after
`init`. A binding that goes through a `var`, `weak` or nullable field is an
error. A `child var` field is a step as long as nothing gives it another object
once `init` is over: the binding would stay with the first one, so such an
assignment is an error. A module does not see what a module that imports it
assigns.

The root of a `tree` is `self`. A nested object attaches through the method its
container's bindings mark `@tree_child` (`QBoxLayout.addWidget`,
`QMenu.addAction`); a layout nested directly in a widget is installed with
`setLayout`; anything else gets its container as Qt parent. A binding
expression whose value never changes (no property reads) is a one-time
assignment.

## Tests

A test file is a `.cute` file listed in `cute_add_test`:

```cmake
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
enable_testing()                          # before cute_add_test
qt_add_executable(todo)
cute_target_sources(todo main.cute)
target_link_libraries(todo PRIVATE Qt6::Widgets)
cute_add_test(todo TARGET todo FILES test/todo_test.cute)   # after it
```

```sh
cmake --build build --target check          # build and run every test
ctest --test-dir build -R adds              # run the tests whose name matches
build/todo.todo_test adds_an_item           # one test without CTest
ctest --test-dir build --output-on-failure  # with what failing tests printed
```

Each file of `FILES` becomes a Qt Test executable `<name>.<file>`, built from the
file. It links one build of the target's `.cute` sources without their `fn main`,
or the library itself when the target is a library with a module name. Each `test`
is a CTest test `<name>.<file>.<function>`, where the function name is the test's
name with every character other than a letter, digit or `_` turned into `_`. A
name that starts with a digit gets `_` in front, and one that is a C++ keyword,
a member of `QObject` (`event`, `parent`) or ends in `_data` gets `_` behind.
Tests run with `QT_QPA_PLATFORM=offscreen`, unless the variable is already set
when the executable is started by hand, and CTest stops one after 60 s.

```cute
import Qt.Widgets

setup { QDir.current().mkpath("data") }       // before each test of this file
cleanup { QDir("data").removeRecursively() }    // after each test, passed or not

test "adds an item" {
    let w = TodoWindow()
    Test.type(w.input, "milk")
    Test.click(w.addButton)
    assert w.list.count == 1
    assert w.status.text == "1 left", "the status follows the list"
}

@timeout(2000) async test "waits for a timer" {
    let timer = QTimer()
    timer.start(10)
    await timer.timeout
    assert timer.isActive()
}

test "a bad index stops the program" {
    let rows = [1]
    assert stops("outside a list") { print("{rows[5]}") }
}

test fn filled(n: Int) -> owned TodoWindow {    // a helper that may assert
    let w = TodoWindow()
    for i in 0..n {
        w.input.text = "item {i}"
        w.add()
    }
    assert w.list.count == n
    w
}
```

| Form | Meaning |
|------|---------|
| `test "name" { }` | one test |
| `async test "name" { }` | a test that can `await`; it may take 5000 ms |
| `@timeout(ms)` | another limit, for an `async test` |
| `setup { }`, `cleanup { }` | at most one of each per file, neither `async` |
| `test fn name(...)`, `test async fn` | a helper that may `assert`, callable from test code only |
| `assert cond`, `assert cond, "note"` | end the test as failed when `cond` is false |
| `assert stops("text") { }` | the block must end the program, with `text` on stderr |

`assert` is allowed in the bodies of `test`, `setup`, `cleanup` and `test fn`,
and in closures written there for `map`, `filter` and `sorted`. A failed one
leaves the body by a C++ exception, which Qt does not let pass through its event
loop, so it is an error in a handler, a connection closure, a binding and a
method, and a test helper cannot be called from them. In a program, `assert(x)`,
`assert [0]` and `assert = v` still mean the function or variable `assert`; in a
test file `assert (a) == b` is an assertion, unless the program declares
`fn assert`.

For `== != < <= > >=` at the top of the condition, both sides are evaluated once,
left to right, and printed:

```
FAIL!  : CuteTests::joins_names() assert names == ["nail", "hammer"]: second element
   left:  ["nail", "saw"]
   right: ["nail", "hammer"]
   Loc: [/path/to/basics_test.cute(18)]
```

Other conditions show their source text. Strings are quoted, structs appear as
`Name(field: value)`, enum cases as `Case(field: value)`, maps and sets in key
order, objects as `Type "objectName"`, `class` objects as `<Type>` and Qt values
as `qDebug` writes them and results as `Ok(6)`, `Ok()` or
`Err(TooMuch(missing: 1))`. `==` is the `==` of the program: floats compare exactly.

A failing `setup` skips the test; `cleanup` runs all the same. An `async test`
that is not done in time fails, and the executable ends after `cleanup`: the
remaining tests of the file are not run when it was started by hand. CTest
starts each test in a process of its own.

`assert stops` starts the executable a second time, which runs `setup` and the
test up to the block and then the block, and has to crash. What the test did
before the block happens twice, so files it writes must be writable twice. The
failure says whether the block kept running, printed something else, or was
never reached by the second run. That run cannot leave a core dump. The block
cannot `await`, and `assert stops` cannot be nested or stand in `setup` or
`cleanup`.

### The `Test` namespace

Test files can use these without an import. The widget functions need
`import Qt.Widgets`.

| Call | Does |
|------|------|
| `Test.click(w)`, `Test.click(w, at: QPoint(x, y))` | a left click |
| `Test.doubleClick(w)`, `Test.doubleClick(w, at: p)` | a left double click |
| `Test.mousePress(w)`, `Test.mouseRelease(w)`, with `at:`, `button:`, `modifiers:` | half a click; `button` is `Qt.LeftButton` unless given |
| `Test.mouseMove(w, at: p)`, with `modifiers:` | a move, with the buttons pressed and not yet released held |
| `Test.type(w, "text")` | one key press per character |
| `Test.key(w, Qt.Key_Return)`, `Test.key(w, key, modifiers)` | one key |
| `Test.spy(object.signal) -> SignalSpy` | records the emissions of the signal |
| `spy.count`, `spy.arg(i, n) -> QVariant` | how often; argument `n` of emission `i` |
| `spy.wait(ms) -> Bool`, `spy.clear()` | wait for the next emission; forget the recorded ones |
| `Test.tempDir() -> String` | a new directory, removed after the test |

A drag is a press, one move or more, and a release. Without a button held a
widget hears a move only after `setMouseTracking(true)`. A point is in the
widget's own coordinates, and `QPoint()`, the default of a press and a release,
is its middle.

`await object.signal` misses a signal emitted before it, which every synchronous
`emit` is. Create a spy first, act, then read `count` or call `wait`.

### Helper files

`HELPERS` names `.cute` files that the test files of one `cute_add_test` call
share, such as fakes. They hold types, functions and `test fn` helpers, and no
tests.

```cmake
cute_add_test(todo TARGET todo HELPERS test/fakes.cute FILES test/store_test.cute test/window_test.cute)
```

The `.cute` files of the application are compiled once for all the tests of the
target. A test file that would need different C++ for one of them is refused,
with the name of the file.

`USES` names libraries with a module name whose modules the test files and
helper files may `import` although the tested target does not use them, such as
fakes in a library of their own. They may use the tested library themselves.

```cmake
cute_add_test(todo TARGET todo USES todo_fakes FILES test/sync_test.cute)
```

### QML

A test file that imports `Qt.Quick` can load the QML of a `qt_add_qml_module`
target and use it as a user would:

```cute
import Qt.Quick

test "adding a habit shows it" {
    let ui = Test.qml()
    ui.setContextProperty("habits", HabitController(MemoryStore(), ManualClock()))
    ui.load("Habits", "Main")
    ui.click(ui.find("newHabit"))
    ui.type("Read")
    ui.click(ui.find("saveHabit"))
    assert ui.find("summary0").property("text").toString().contains("Read")
}
```

| Call | Does |
|------|------|
| `Test.qml() -> QmlTest` | a QML engine of its own, gone at the end of the test |
| `ui.setContextProperty("name", object)` | gives QML a QObject made in Cute; call it before `load` |
| `ui.load("Module", "Type")`, `ui.load(m, t, ["p": QVariant(1)])` | creates the window or component, with initial properties |
| `ui.find("objectName")`, `ui.findAll(name)`, `ui.exists(name)` | the one object of that name; all of them; whether there is one |
| `ui.click(item)`, `ui.doubleClick(item)` | a click in the middle of the item |
| `ui.mousePress(item)`, `ui.mouseMove(item, at: p)`, `ui.mouseRelease(item)` | as for widgets, with `at:`, `button:` and `modifiers:`; `at` is in the item |
| `ui.type("text")`, `ui.key(Qt.Key_Return)`, `ui.key(key, modifiers)` | keys to the item with the focus |
| `ui.waitUntil(ms, \|\| cond) -> Bool`, `ui.wait(ms)` | runs the event loop |
| `ui.quitRequested() -> Bool` | whether QML called `Qt.quit()` or `Qt.exit()` |
| `ui.grab()`, `ui.grab(item) -> QImage` | a picture of the window or of one item |

Properties are read and written with `property` and `setProperty`. A QML error
or warning fails the test with its text.

### Limits

- A test of an executable sees what its `.cute` files declare. A test of a
  library with a module name (`cute_add_test(x TARGET <library> ...)`) links
  the library and sees its private top-level declarations too. A library
  without a module name cannot be tested. A `private` member of a type stays
  private.
- C++ sources and `qt_add_resources` files of an executable are not part of its
  tests. C++ that the program needs must be in a library the target links.
- A test cannot override a method of a library unless it is `@virtual` or a
  requirement of an interface.
- An `async` call that a test does not `await` can fail after the test has ended,
  and is then reported for a later one or not at all.
- The list of tests is made by running the executable after each build, which
  does not work when cross compiling.

## Calling Qt

**Results that view text.** A Qt function that returns `QStringView`,
`QByteArrayView`, `QAnyStringView`, `QLatin1StringView` or `const char *` gives a
`String` or a `QByteArray` in Cute. The text is copied as the call returns, so
nothing can dangle:

```
let lang = reader.attributes().value("lang")     // QXmlStreamReader
```

**Texts whose null matters.** Some Qt methods treat a null text unlike an empty
one, and `""` is never null in Cute. Their parameters take `null`, also from a
`String?` or `QByteArray?`: the `set...` methods of `QUrl` for the authority,
user info, user name, password, host, query and fragment, the value of
`QUrlQuery.addQueryItem`, and the value of `QNetworkRequest.setRawHeader`:

```
url.setUserInfo(null)      // no user; "" would leave the "@"
query.addQueryItem("flag", null)   // "flag", not "flag="
```

**Parameters that Qt fills in.** Where C++ takes a pointer or a non-const
reference to write through, pass a `var` of exactly that type:

```
var ok = false
let n = "2.5".toDouble(ok)
var error = QJsonParseError()
let doc = QJsonDocument.fromJson(bytes, error)
if doc.isNull() { print(error.errorString()) }
```

**Bytes and flags.** `data[i]` and `data.at(i)` give the byte of a `QByteArray`
as a number from 0 to 255, and end the program outside it, as with a list.
`data.split(separator)` gives the pieces between a separator of one byte or
more. A `String` given to `append`, `prepend`, `insert`, `push_back` or
`push_front` goes in whole, as its UTF-8, also past a zero byte. A function
that takes a name as `const char *`, such as `setProperty`, reads it up to the
first zero byte. `flags.testFlag(QIODevice.Text)` asks a Qt flags value for one flag, and the
name of a flags type called with nothing, `QFileDevice.Permissions()`, is the
value with none set.

**Dropped data.** `event.mimeData()` of a `QDropEvent`, and of the drag events,
is what is being dragged. Qt declares it `const`; Cute has no such thing, so
change nothing in it.

**Nested types** are written with a dot: `QTextEdit.ExtraSelection()`.

**Free functions** of Qt whose names start with `q` are called as in C++:
`qEnvironmentVariable`, `qgetenv`, `qputenv`, `qVersion`, `qRgb`. A function of
the program with the same name wins. A function that C++ declares as a template
has no signature to read, so only these are bound, and a job may call them:
`qAbs`, `qMin`, `qMax` and `qBound` for `Int` and for `Float`; `qSqrt`, `qPow`,
`qExp`, `qLn`, `qSin`, `qCos`, `qTan`, `qAsin`, `qAcos`, `qAtan`, `qAtan2`,
`qHypot` and `qFabs` of `Float`; `qFloor` and `qCeil`, which give an `Int32`;
and `qDegreesToRadians` and `qRadiansToDegrees`. `qRound`, `qRound64`,
`qFuzzyCompare`, `qFuzzyIsNull`, `qIsNaN`, `qIsInf` and `qIsFinite` are there as
well. `char16_t` and `char32_t` are `UInt16` and `UInt32`, so `c.unicode()` is a
number.

**Numbers as text.** `String.number(255, 16)` is `ff`. A `Float` takes a format
letter and a precision, `String.number(x, "f", 2)`, as in Qt; a format other
than `e`, `E`, `f`, `F`, `g` or `G` ends the program with a message.

**Devices and pictures.** A stream, reader, writer or painter keeps the device
it was given, and the device stays until that object is gone. A painter on a
picture that is a value (`QImage`, `QPixmap`, `QPicture`) needs the picture to
stay: declare the picture before the painter, or call `end` on the painter
first. The program stops with a message when a picture goes while it is being
painted on, and when it is assigned a new value or loaded again meanwhile.

**Finding a child.** `w.findChild<QPushButton>("ok")` looks among the children
of a QObject, and among theirs, for one of that class with that object name, and
gives a `QPushButton?`, borrowed like the result of `as?`. Without a name,
`w.findChild<QPushButton>()` takes the first of the class. On a `QWidget?`,
`w?.findChild<QPushButton>("ok")` is `null` when `w` is.

**Properties by name.** Every QObject has `property(name)` and
`setProperty(name, value)`, which use `QVariant`.

**`QVariant` of values.** `QVariant(x)` wraps numbers, text and the values of
Qt Core. With `import Qt.Gui`, `Qt.Widgets` or `Qt.Qml` it also wraps the values
of those modules, such as `QFont`, `QColor`, `QIcon` or `QSizePolicy`, and has a
reader for each, named after the class without its `Q`: `toFont()`, `toColor()`,
`toIcon()`. A variant that holds something else reads as the empty value.

```
item.setData(QVariant(QColor("#abcdef")), Qt.ForegroundRole)
let colour = model.data(index, Qt.ForegroundRole).toColor()
```

## Background work

`await background f(x)` runs a call on another thread and gives its result
while the event loop goes on. Without `await`, `background f(x)` starts the job
and gives its handle.

```
struct Point {
    x: Int
    fn doubled() -> Int { x * 2 }
}

fn words(text: String) -> Int { text.split(" ").size() }

async fn main() {
    print("{await background words("a b c")}")
    print("{await background Point(2).doubled()}")
}
```

The call is of a function, or of a method of a struct that does not change it.
A generic function takes its type arguments from the arguments. The arguments are evaluated on this thread and copied; the job shares
nothing with the caller. When the object whose method is waiting is deleted, or
the program quits, the job is cancelled and the code after `await` does not run.

```
let job = background words("a b c")   // Job<Int>
job.cancel()
let n = await job                     // Int?, null when the job was cancelled
```

`await job` gives `R?` (for `R?` itself nothing is added, and for a job that
returns nothing it gives whether the job ran to its end). It may be written
more than once. A job is cancelled by `cancel`, when the last handle to it is
dropped, when an object is deleted that the awaiting function works on, and when
the program quits. A cancel also takes a result that was not read yet. A handle
that is not used is an error:

```
this job is cancelled at once: keep the handle or `await` it
```

Cancelling is a request: the job looks at `cancelled()`, which is `false` outside
a job. At the end of the program the jobs get two seconds to stop, and then the
process ends with the code of `main`. The tests of a file cancel and wait for
their jobs after each test. An `async fn` of a `class` keeps its instance alive,
so dropping the last reference outside it does not cancel what it awaits.

A function whose last parameter is a `Sink<P>` sends pieces while it works, and
the launch leaves that argument out:

```
fn numbers(count: Int, out: Sink<Int>) {
    for i in 0..count {
        if !out.send(i) { return }
    }
}

async fn main() {
    let s = background numbers(100)          // Stream<Int, Unit>
    while let batch = await s.next() {       // everything that is queued, as [Int]
        print("{batch.size()}")
    }
    print("{await s}")                       // true: it ran to its end
}
```

`send` waits while the queue is full (1024 pieces, `out.setLimit(n)` changes it)
and returns `false` when the job was cancelled. `next` gives `null` when the job
has ended and everything was read, or when it was cancelled, and always goes
through the event loop. `await s` gives the result and throws away the pieces
that were not read. Two coroutines waiting in `next` of one stream stop the
program. A stream is kept in a handle: `await background numbers(1)` is refused.
A `Sink` is only a parameter: it can be passed on and captured by a local
closure, never stored, returned or kept in a variable.

A function that waits for a signal stops there when the sender is deleted, and
when one of the objects it works on is, also if the signal would never come.
What it holds is freed then.

`Job<R>` is the type of a handle, for a field or a parameter. A program that
declares a type of this name has its own instead. Handles stay on the main
thread.

What may go in and come out: `Unit`, numbers, `Bool`, `String`, `null`, ranges,
lists, sets, maps, optionals and `Result` of these, and structs and enums of the
module whose fields are such values. Objects, class instances, interface values,
function values and Qt's types may not:

```
`label` cannot go to the background: a `QLabel` belongs to the thread that made it; pass the values you need
```

A function may run in a job when all it does is known to be safe there. This is
found from its body and from every function it calls, and the error names the
chain:

```
`summarize` cannot run in the background: it calls `warn`, which calls `QMessageBox.information`, which is not marked safe there
```

Safe are: values of the types above and closures written in the job; the
functions, constants, interfaces, classes, objects and struct types of the
module, generic or not, under the same rule, with their default values, `init`,
`deinit`, handlers and overrides. A call of a `@virtual` or interface method is
a call of every version of it. A constant may be read when its type may cross.
Also
signals between objects that the job made; `print`, `abs`, `min`, `max`, `Int`,
`Float`, `Ok`, `Err`; the methods of lists, sets, maps and ranges; the methods
of `String` that only read it, and most that change it; and what the bindings
mark.

`QDirIterator` is not safe there, because Qt's documentation says nothing about
it. A job walks a tree of directories with `QDir.entryInfoList`, and does not
follow links to directories:

```
fn files(root: String) -> [String] {
    var found: [String] = []
    var waiting = [root]
    while !waiting.isEmpty() && !cancelled() {
        let dir = QDir(waiting.takeLast()!)
        for entry in dir.entryInfoList(QDir.Files | QDir.Dirs | QDir.NoDotAndDotDot, QDir.Name) {
            if !entry.isDir() {
                found.append(entry.fileName())
            } else if !entry.isSymLink() {
                waiting.append(entry.absoluteFilePath())
            }
        }
    }
    found
}
```

The bindings mark a type `@background` when a job may create it and call its
non-static methods, `@sendable` when a copy may also go to another thread, a
single member `@background` (statics need this), and take one out with `@main`.
The list is in `bindings/qt6/overrides`. It has `QByteArray`, `QDate`, `QTime`,
`QDateTime`, `QUrl`, `QUuid`, `QRegularExpression`, the `QJson` values, points,
sizes, rectangles, `QColor` and `QImage`, which may cross, and `QFile`,
`QSaveFile`, `QDir`, `QFileInfo`, `QTextStream`, `QImageReader`,
`QImageWriter`, `QPainter`, `QElapsedTimer`, `QCryptographicHash`, `QLocale`,
`QThread.msleep` and a few static functions of `String`.

Everything else is refused, because nothing has looked at it: object trees,
unmarked parts of Qt, `async` and `@unchecked` code, and starting another job.

`@background` on a function or method checks it where it is declared, so that a
library finds its own mistakes:

```
@background
fn width(p: Point) -> Int { p.x }

object Meter: QObject {
    @virtual @background fn unit() -> String { "m" }
}
```

On a `@virtual` or interface method it holds for every override and
implementation, in whatever module. A named module needs it on one that its jobs
call, because an importer can add versions. A module that uses another can run
in a job only what is marked `@background` there; it cannot create the classes
and objects of the other module, or read its constants. `@background` on a
`@cpp` declaration is a promise that nothing checks.

`background` is a word of the language only when a name follows it on the line.

## Qt threads

Nothing checks what a Qt thread touches, so code that starts one says so with
`@unchecked`:

```cute
@unchecked object Worker: QThread {
    var n: Int = 0
    override fn run() { n += 1 }
}

@unchecked fn startOn(thread: QThread, worker: QObject) { worker.moveToThread(thread) }
```

The mark goes on an `object`, a method or a free function; a marked object
covers all its methods. Only marked code may derive from `QThread`, construct
one (or a Qt class derived from it), call or take as a value `moveToThread`,
`QThreadPool.start`, `tryStart`, `startOnReservedThread` and
`QQuickWindow.scheduleRenderJob`. The mark does not spread: code that makes an
object of a marked class or calls a marked function needs none. It switches no
other check off. The static functions of `QThread` need no mark.

## Attributes (bindings and user code)

`@parent` (constructor parameter that sets the Qt parent), `@transfer`
(parameter takes ownership), `@owned` (return value is owned by the caller),
`@owned(deleteLater)` (owned, deleted with `deleteLater()`), `@tree_child`,
`@stored` (a parameter of function type that may be kept),
`@unchecked` (see [Qt threads](#qt-threads)),
`@cpp(header: "...", name: "...")`, `@qml`, `@invokable`. The attributes that
occur only in generated bindings are described in `crates/cute-bindgen`. One of
them is `@static`, which marks a static function of Qt, called as
`QDate.currentDate()`. A type of the program has no static functions: write a
function outside the type. `cutec` refuses `@static` there.

For items (objects that are not QObjects), bindings say what a method does to
those its receiver owns: `@lends` (the result goes with the receiver),
`@lends_kept` (the same, but `clear()` leaves it), `@releases` on a parameter or
method (the item leaves), `@releases_self` (the receiver moves),
`@releases_all` (items leave in a way the result type does not show),
`@clears` (deletes what was lent) and `@drops` (deletes some of what the
receiver holds).

## Built-ins

`print(String)` writes a line to stdout. `abs`, `min`, `max`. On `[T]` and ranges:
`map`, `filter`, `sorted`, `contains`, and every `QList` method. `[String]`
also has every `QStringList` method (`join`). `map`, `filter` and `sorted` work
on the collection as it was when they were called, whatever the closure does to
it. A list of `T?` or `weak T?` of
objects also has `live()`, which gives a `[T]`. `sleep(ms)` inside `async fn`.
A list literal with
`null` in it, such as `[1, null]`, is a list of `T?`. An empty set is written
`[]` where a `Set<T>` is expected, as in `var seen: Set<Int> = []`; `Set<Int>()`
is not a constructor. The methods of the
built-in types are declared in `bindings/qt6/Cute.qapi`.
