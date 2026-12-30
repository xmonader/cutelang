# Plain Qt objects

Written against commit cac20cc. Status: proposed. Facts about today's code are cited by file and line. The refusals under "The problem" and "Related faults" were run with `cutec check /dev/stdin` using `target/release/cutec`. The leak was measured with LeakSanitizer: 453,120 bytes in 1,920 allocations after 1,000 rounds of `addRect` and `removeItem`. The first two faults under "Related faults" were run under AddressSanitizer with freed memory overwritten, and both crash. Statements about what Qt does at run time come from Qt's documented behaviour, and those marked (probe) must be pinned by a C++ test in step 3.

## The problem

A program cannot make its own graphics item, list item or undo command.

```cute
import Qt.Widgets
object Box: QGraphicsItem {
    override fn boundingRect() -> QRectF { QRectF() }
    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {}
}
```

This gives ``` `QGraphicsItem` is not a QObject ``` (`crates/cutec/src/symbols.rs:2501`), ``` its `paint` has no Cute spelling ``` (`emit.rs:3137`, `check_abstract`) and ``` `paint` does not override anything ``` (`emit.rs:1700`).

- A field cannot refer to an item weakly (`symbols.rs:1821`, `2603`).
- `scene.removeItem(item)` returns nothing (`bindings/qt6/QtWidgets.qapi:4390`). The item then has no owner and no way to be deleted: 453 KB in 1,000 rounds.
- `apps/diagram` puts each element under an empty `QGraphicsTextItem`, because that is a QObject that a field can name and `deleteLater()` can delete (`apps/diagram/src/ui/mirror.cute:4-8`).

`paint` has no spelling because `const QStyleOptionGraphicsItem *` is mapped to `@cptr` (`crates/cute-bindgen/src/extract.rs:591`) and any const pointer makes a method inexact, which removes `@virtual` and `@pure` (`extract.rs:729-743`). The class is then marked `unmapped_pure("paint")` (`extract.rs:1004`).

### Related faults that exist today

| Fault | Effect |
|-------|--------|
| `setCurrentBlockUserData` has no `@transfer` (`QtGui.qapi:6062`); `QTextBlock.setUserData` has it (`overrides/QtGui.txt`) | A temporary is deleted while the block holds it, and used again by the document: a crash in `QTextDocumentPrivate::clear` at the next `setPlainText`. Accepted by `cutec check`. |
| `destroyItemGroup` says nothing about deleting (`QtWidgets.qapi:4376`) | A reference to the group stays "alive": `g.childItems()` afterwards crashes. |
| `removeFromGroup` (`QtWidgets.qapi:4019`) on a group that is in no scene | The item is left with no owner (probe). |
| `QTreeWidgetItem.removeChild`, `QLayout.removeItem`, `setParentItem(null)` outside a scene | The same: a leak. |

## The design in one paragraph

`object Box: QGraphicsItem` is allowed for a fixed set of Qt classes. Such a class is a C++ subclass without moc. It records itself before the Qt base is built and removes the record when it dies, so every reference to it notices its death, whoever deletes it. Who owns an item is asked of the item (`scene()`, `parentItem()`, `listWidget()` and so on) where Qt can answer, and recorded at the call (`cute::Takeovers`) where it cannot. A call that leaves an item with no owner returns it as `owned`, so a program that ignores the result deletes it.

## Which classes may be a base

A QObject class follows today's rules. A class that is not a QObject may be a base when all three hold:

1. Its destructor is virtual. `cute-bindgen` asks the compiler (a new bit beside those at `extract.rs:25-35`). Without it, `delete` through Qt's pointer would not run the program's destructor.
2. Every pure virtual can be spelled (`unmapped_pure` stays the check).
3. An override file marks it `@subclass`. The mark means somebody wrote down who deletes objects of this family.

| Family | Base? | Notes |
|--------|-------|-------|
| `QGraphicsItem`, the shape, path, pixmap and group items | yes | virtual destructor |
| `QGraphicsObject`, `QGraphicsTextItem`, `QGraphicsWidget` | yes (QObject) | allowed today unless `paint` is pure; gain the item ownership rules |
| `QUndoCommand` | yes | `push` may delete the command at once |
| `QListWidgetItem`, `QTreeWidgetItem`, `QTableWidgetItem`, `QStandardItem` | yes | |
| `QLayoutItem`, `QSpacerItem` | yes | six pure virtuals, all already bound |
| `QTextBlockUserData` | yes | data only; read back with `as?` |
| `QLayout` | yes, already (QObject) | `examples/14-flow-layout` |
| `QSyntaxHighlighter` | yes, already (QObject) | needs only the user data fix |
| `QValidator` | no, not yet | QObject, but `validate` takes `QString &` and `int &` |
| `QRunnable` | no | a pool thread deletes it; use `await background` |
| `QStyleOption` and its kin | no | values (structs); they only matter as parameter types |

### How deletion is noticed

A **program's item** is always noticed. **Qt's own items** (from `addRect`, `item(i)`, a drop) have no code of ours. They keep today's watch against the lender (`runtime.h:328`, `578`) with the holes listed in `docs/DESIGN.md:326`.

The generated class has two parts:

- A first base `cute::Enroll<Box>`, which calls `Registry::enroll(this, sizeof(Box))`. Bases are built in declaration order, so the record exists before the Qt constructor can call anything that sees the object (`QListWidgetItem(listview)` does).
- A first member `cute::Retire<Box>`. It is destroyed after all other members and before the Qt base, and also retires the records of Qt-made children that the base destructor is about to delete.

`enroll` differs from `add` (`runtime.h:336`) in that it keeps a tracked record that starts at the same address and extends it. A class derived from `Box` enrolls with its own size. A lending method that later returns the object leaves the record alone (`runtime.h:464`). `cute::Tracked` (`runtime.h:496`) stays for Qt classes that Cute creates.

### What references mean

| Written | Program's item class (`Box`) | Qt's type (`QGraphicsRectItem`, `QGraphicsItem`) |
|---------|------------------------------|--------------------------------------------------|
| `Box` local or parameter | checked: stops when used after death | as today |
| `weak Box?` field or local | reads null after death | refused |
| `[Box]` | reading a dead element stops | as today |
| `[weak Box?]`, `[Int: weak Box?]` | a dead element reads null | refused |
| `[owned Box]`, `[K: owned Box]` | owns those that nothing else owns | as today |
| `child Box` field | only in an item class, set from `Box(parent: self)` | the same |
| held across `await`, captured by a stored closure | allowed | as today (`lower.rs:3968`, `symbols.rs:335`) |

`weak QGraphicsItem?` stays refused even if every value put in is a `Box`. The type does not say so, and a weak reference that fails to read null is a crash.

## Ownership

### The rule

An item has one owner at a time:

1. the Qt container or parent it is in, or else
2. the one `cute::Owned` that holds it.

`Owned` deletes an item only when the item says nobody else has it. This is the rule QObjects already follow with `parent()` (`runtime.h:786`).

| Family | "Somebody else has it" |
|--------|------------------------|
| graphics item | `scene()` or `parentItem()` |
| list widget item | `listWidget()` |
| tree widget item | `treeWidget()` or `parent()` |
| table widget item | `tableWidget()` |
| standard item | `model()` or `parent()` |
| layout item, undo command, text block data | Qt cannot be asked: `Takeovers` (`runtime.h:191`) |

Takeovers stay for all families, because they are checked first and Qt may already have deleted the object. Asking covers paths that no binding describes: C++ code, the `parent` property of `QGraphicsObject`, a binding with a missing mark.

### Calls that hand an item back

A call that can leave an item with no owner is marked `@hands_back` and returns `owned T?`. The result is the item if it had an owner before the call and has none after it, and null otherwise.

| Call | Result |
|------|--------|
| `scene.removeItem(i)` | `owned QGraphicsItem?`; null if `i` was not in this scene |
| `i.setParentItem(p)`, `i.setGroup(g)`, `group.removeFromGroup(i)` | the item, only if it ends with no scene and no parent |
| `treeItem.removeChild(c)` | `owned QTreeWidgetItem?` |
| `layout.removeItem(i)` | `owned QLayoutItem?`, if `i` was in the layout (Qt cannot be asked, so the helper looks) |

`take...` calls already return `owned` (`overrides/QtWidgets.txt`).

A result that is not stored is deleted at the end of the statement, like any new object (`docs/SYNTAX.md`, "A new object that a statement does not store"). The item's children go with it, and their records are retired first.

This changes behaviour. `scene.removeItem(x)` followed by `other.addItem(x)` now stops. Write `other.addItem(x)`, which moves it, or `other.addItem(scene.removeItem(x)!)`. The checker reports a later use of the same name in the same body. `tests/run/item_moves/main.cute` uses the old form for `removeItem` and `removeChild` and must be edited.

### When deleting at once is not allowed

Qt does not allow an item to be deleted while it handles its own event, and changing the items of a scene during painting is undefined.

Each override in an item class holds a `cute::InItem` guard, a thread-local stack of the items whose code is running. It applies to graphics items as follows.

| Situation | What happens |
|-----------|--------------|
| the item to delete, or a descendant of it, is on the stack | removed from the scene now, deleted when the event loop runs next |
| the item is a QObject (`QGraphicsObject`) handed back and ignored | `deleteLater()`, because its signals may be running |
| `removeItem` or deletion while a `paint` is on the stack | stops: `a paint method cannot change which items there are` |
| `scene.clear()` or `destroyItemGroup` that would delete an item on the stack | stops: `this would delete the item whose method is running` |
| anything else | deleted at once |

A queued item is held by a `cute::Owned` in a queued call. If something adds it to a scene again first, the ownership rule keeps it. References read it as alive until it is deleted. The queue is emptied by a post routine at exit.

The guard does not see a Qt item's own code, or `scene.deleteLater()` chosen badly in C++. See Risks.

### Who deletes, call by call

| Event | Who deletes, and when |
|-------|-----------------------|
| `Box()` | the `Owned`, at the end of its scope |
| `Box(parent: p)` | `p`, with itself |
| `scene.addItem(i)` | the scene. The `Owned` stays a reference. A child of a parent outside the scene leaves that parent. |
| `other.addItem(i)` while in a scene | the other scene |
| `i.setParentItem(p)` | `p`, or the owner of `p`'s scene |
| `i.setParentItem(null)` in a scene | still the scene |
| `scene.createItemGroup(..)`, `group.addToGroup(i)` | the group |
| `scene.destroyItemGroup(g)` | the group at once (`@destroys`); its children pass to its parent or the scene |
| `scene.clear()`, deletion of the scene | every item in it, now; `deinit` runs, weak references read null |
| `listWidget.addItem(i)`, tree and table equivalents | the widget |
| `takeItem`, `takeChild`, `takeTopLevelItem`, `takeRow` | the result's `Owned` |
| `clear()`, `setItem` over a cell, `removeRow` | Qt, at once |
| deletion of the list, tree, table or model | Qt, with all items |
| `undoStack.push(c)` | the stack; if `c` is obsolete or merged, inside `push` (probe) |
| `undoStack.clear()`, `setUndoLimit`, `push` after `undo` | the stack |
| `QUndoCommand(parent: c)` | `c` |
| `layout.addItem(i)`, `takeAt` | the layout; then the result's `Owned` |
| `setUserData`, `setCurrentBlockUserData` | the document, when replaced or the block goes |

Both orders work. If the Qt owner dies first, the record says dead and the `Owned` does nothing. If the `Owned` goes first, it finds an owner (or a takeover) and does nothing.

Qt's `clone()` and drag and drop make plain Qt items. A program that needs its own class there overrides `clone` (`-> owned QStandardItem?`) or sets an item prototype. Otherwise `as?` gives null.

## Several bases, casts, `type()`

`QGraphicsObject` is a QObject and also a `QGraphicsItem`; `QGraphicsWidget` is also a `QGraphicsLayoutItem`. The bindings record the second base with `@also` and `ancestors` walks it (`symbols.rs:2950`).

- A program class has one Qt base. The names after it are interfaces.
- For signals and an item together, derive from `QGraphicsObject`. Such a class is a QObject in every way (moc, `signal`, `prop`, `weak`) and an item for ownership.
- `Box` converts to `QGraphicsItem` implicitly. Records are address ranges, so both pointers find the same one.
- A layout that is deleted through its parent is noticed through its QObject side, as today (`runtime.h:523`).

`as?` stays `qobject_cast` between QObjects (`lower.rs:4500`). From any other polymorphic type it becomes `dynamic_cast`, for a target that is a subclass of the source. The result borrows from what the source borrowed from. There is still no cast between a class and an interface.

`type()` is Qt's own tag and `as?` does not use it. A program may override it (`override fn type() -> Int32`), and `cutec` generates nothing. A subclass of a Qt item that does not override it answers as that Qt class to `qgraphicsitem_cast` in C++ code.

## What works in a plain class

"Plain" means no QObject among the bases.

| Feature | Works | Notes |
|---------|-------|-------|
| fields, defaults, `owned`, `weak`, `[..]` | yes | |
| `init`, `super.init` | yes | `@parent` passes to Qt's constructor |
| `deinit` | yes | runs when Qt deletes too. In a dying scene, do not use `scene()`. |
| methods, `private`, `@virtual`, further subclasses | yes | |
| `override` of Qt virtuals, also `const` and `protected` | yes | `const` forwards to a plain member, as today (`emit.rs:1545`) |
| protected Qt methods such as `prepareGeometryChange` | yes | on `self`, under today's rule for protected members |
| `super.method()` | yes | refused for a pure method |
| interfaces | yes | |
| stored closures that capture `self` | yes | a checked reference |
| function-typed fields | yes | the replacement for a signal |
| modules | yes | today's rule for `@virtual` across modules |
| tests, test overrides | yes | |
| `signal`, `on` in the type body, `slot`, `@invokable`, `@qml` | no | they need moc; use `QGraphicsObject`, a function field, or a handler in the owning QObject |
| `prop` | no | use `var` and a method that calls `update()` |
| `tree` | no | it attaches children through QObject parents |
| `async fn` | no, at first | the guard for a waiting method watches QObjects only (`runtime/cute/async.h`) |
| type parameters | no | `object` is never generic |

A field or method with the name of an inherited member must be refused. `QGraphicsItem` has `shape()`, `data()` and `pos()`, which are natural field names.

### Parameters Cute cannot spell today

- `const T *` where `T` is a value (`@cptr`): `override` takes `T`. The method keeps `@virtual`. The C++ takes the pointer and copies it into a local `T`.
- `const T *` where `T` is an object: only methods marked `@const_cast` in an override file, at first `QUndoCommand.mergeWith`. The override takes `T?`.
- `T &` out parameters (`QValidator.validate`): not in this design.
- `operator<` (sorting of list, tree and standard items): not in this design.

## Generated C++

```cute
import Qt.Widgets
object Dot: QGraphicsItem {
    var radius: Float = 4.0
    override fn boundingRect() -> QRectF { QRectF(-radius, -radius, radius * 2.0, radius * 2.0) }
    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {
        painter.drawEllipse(boundingRect())
    }
}
```

The intended golden files (`tests/emit/item.cute`, without include lines and `#line` marks):

```cpp
class Dot;

class Dot : private cute::Enroll<Dot>, public QGraphicsItem {
    cute::Retire<Dot> cute_retire_{this};
public:
    explicit Dot(QGraphicsItem* parent = nullptr);
    QRectF boundingRect() const override { return const_cast<Dot *>(this)->cute_body_boundingRect(); }
    QRectF cute_body_boundingRect();
    void paint(QPainter* painter, const QStyleOptionGraphicsItem* option, QWidget* widget) override;
    double radius{4.0};
    cute::Selves cute_selves;
};
```

```cpp
Dot::Dot(QGraphicsItem* parent) : cute::Enroll<Dot>(static_cast<void *>(this), sizeof(Dot)), QGraphicsItem(parent) {
}

QRectF Dot::cute_body_boundingRect() {
    const cute::InItem cute_in(this);
    return QRectF(-this->radius, -this->radius, this->radius * 2.0, this->radius * 2.0);
}

void Dot::paint(QPainter* painter, [[maybe_unused]] const QStyleOptionGraphicsItem* cute_option, [[maybe_unused]] QWidget* widget) {
    const cute::InItem cute_in(this, cute::InItem::Painting);
    [[maybe_unused]] const QStyleOptionGraphicsItem option = *cute_option;
    const cute::Running cute_me(this);
    painter->drawEllipse(cute_me.get()->boundingRect());
}
```

## Error messages

| Situation | Message |
|-----------|---------|
| base without `@subclass` | ``` `QStyle` cannot be a base type: nothing says who deletes its objects ``` |
| no virtual destructor | ``` `X` cannot be a base type: Qt could delete it without running `deinit` ``` |
| `QRunnable` | ``` `QRunnable` cannot be a base type: a pool thread deletes it; use `await background` ``` |
| signal, slot, handler, prop, tree | ``` `Box` is not a QObject, so it cannot have a `signal`; derive from `QGraphicsObject` or use a function field ``` (the last advice only for items) |
| two Qt bases | ``` `QGraphicsItem` is not an interface; an object has one Qt base (`QGraphicsObject` is both) ``` |
| weak to a Qt type | ``` `QGraphicsRectItem` cannot be `weak`: Qt creates such objects and nothing notices their deletion; declare a subclass ``` |
| use after ignored removal | ``` `dot` was deleted by `removeItem`; keep the result to go on using it ``` |
| async method | ``` an `async fn` needs a QObject, and `Box` is not one ``` |
| name clash | ``` `shape` is already a method of `QGraphicsItem` ``` |
| run time, in paint | ``` a paint method cannot change which items there are ``` |
| run time, clear | ``` this would delete the item whose method is running ``` |

## Decisions

| Question | Recommendation and reason |
|----------|---------------------------|
| New keyword or `object` | `object`. It already means a type with identity, a Qt base and overrides, and the refusals name the few things that need moc. |
| Any class with a virtual destructor, or a list | A list (`@subclass`). Ownership of each family is written by hand, and a missing fact is a double delete. |
| How death is noticed | A record made by the class itself. It works whoever deletes, and reuses the registry that all references already consult. |
| Who owns, annotations or asking | Ask the object where Qt can answer. It stays right when a binding mark is missing or C++ code moves the item. |
| Ignored `removeItem` | Delete the item. This is what a dropped new object and a dropped `takeAt` already do, and the other answer keeps the leak. |
| A separate `scene.deleteItem` instead | No. Every existing program would keep leaking until somebody noticed and edited it. |
| Removal inside the item's own handler | Defer the deletion. Refusing would forbid the ordinary "click to close" item. |
| Removal inside `paint` | Stop with a message. Qt gives no safe way to do it, and deferring would hide the fault. |
| `weak` for Qt's item types | Keep refusing. A subclass is one line and gives a reliable answer. |
| `as?` mechanism | `dynamic_cast`. `type()` is only right if every class overrides it. |
| Signals on plain items | Refuse. Qt already offers `QGraphicsObject`, and a second signal mechanism would need its own lifetime rules. |
| `QRunnable` | Refuse. Deletion and `deinit` would run on a pool thread, and `background` covers the use. |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| `class` with an extern base (the sketch in `docs/DESIGN.md:549`) | A `class` is reference counted, and Qt's container would be a second owner. |
| Make `addItem` take `owned T` | Refuses helpers that add a borrowed item (`docs/DESIGN.md:418`). |
| Generate a QObject companion for each item | Two objects with two lifetimes, and Qt's items would still have none. |
| Defer every item deletion | `deinit` would no longer run at a known point outside handlers. |

## Left out

- `QValidator` and other overrides with out parameters.
- `operator<`, `QGraphicsLayout` and `QGraphicsLayoutItem` as program bases, unnamed constants such as `QGraphicsItem.UserType`.
- `async` methods, `tree` and type parameters in plain classes.
- Watching Qt's own items better than today.
- `QRunnable`.

## Changes by file

| File | Change | Lines |
|------|--------|-------|
| `cute-bindgen` `extract.rs`, `overrides.rs`, `render.rs` | virtual destructor bit, `@subclass`, `@hands_back`, `@destroys`, `@const_cast`, `@cptr` keeps `@virtual` | 100 |
| `bindings/qt6/overrides` and regenerated `.qapi` | marks, the missing `@transfer` | 70 |
| `symbols.rs` | base rules, plain classes, `weak` and `child`, refusals | 220 |
| `lower.rs`, `lower/owned.rs` | hand back, `as?`, removed names, `await` and captures | 300 |
| `emit.rs` | plain class, constructor, exact override signatures, guards | 320 |
| `runtime/cute/runtime.h` | `Enroll`, `Retire`, `InItem`, owner questions, `hand_back`, queue | 280 |
| tests | emit, fail, run, sanitizer and leak | 1000 |
| docs, `apps/diagram` | | 300 |

About 2,600 lines. These are estimates.

## Risks

1. A wrong `@subclass` or `@hands_back` fact is a double delete or a leak. Each family needs its own run under the sanitizer.
2. The asking rule depends on Qt resetting `view`, `model` and `scene` on removal (probe).
3. A Qt item's own handler (no guard) can reach `clear()` on its scene, and so can any code connected to it. This is possible today.
4. `QUndoStack.clear()` from a command's own `redo` returns into a deleted command. `Selves` stops Cute code, not Qt's.
5. `deinit` during `~QGraphicsScene` sees a half destroyed scene.
6. Qt crashes on some reparentings across two scenes (noted in `tests/run/item_moves`). Nothing here prevents it.
7. The ignored `removeItem` change can stop a program that worked (and leaked). The checker sees only uses in the same body.
8. A guard on `boundingRect` and `paint` costs a few stores per call. Not measured.

## Implementation steps

Each step can be merged alone. "Sanitizer" means `CUTE_SANITIZE=1 scripts/run_examples.sh`. That run sets `detect_leaks=0`, so the leak tests need their own target: LeakSanitizer on, a suppression file for Qt, and one program that leaks on purpose to show the check works. This has not been tried.

| # | Step | Depends on | Acceptance test |
|---|------|------------|-----------------|
| 1 | Fix `setCurrentBlockUserData` and `destroyItemGroup` (50) | none | A highlighter sets user data 1,000 times under the sanitizer. A destroyed group reads null. |
| 2 | Owner questions, `@hands_back`, subtree retiring, deferral of QObject items, the checker message (450) | none | 1,000 rounds of `addRect` and `removeItem` with the leak check: clean. `item_moves` updated. Programs 3 and 4. |
| 3 | `Enroll`, `Retire`, `InItem` in the runtime, driven by hand-written C++; the Qt probes (450) | 2 | A scene, list and undo stack delete subclasses in every order under the sanitizer. Each (probe) statement has an assertion. |
| 4 | Plain classes for undo commands, list, tree, table and standard items, user data; `weak`, `as?` (800) | 3 | Programs 6 to 10 and 12. Golden files for one list item. |
| 5 | `@cptr` overrides; graphics and layout items (600) | 4 | Programs 1, 2, 5, 11. The golden item above. A paint through `scene.render`. |
| 6 | `apps/diagram` rewrite and documents (250) | 5 | The four diagram tests pass. 1,000 rounds of add and delete leave no leak. `large_test` times are no worse than the README table. |

## Twelve programs

All use `import Qt.Widgets`, and `main` begins with `let app = QApplication(args)`. `Dot` is this class:

```cute
object Dot: QGraphicsItem {
    var n: Int = 1
    override fn boundingRect() -> QRectF { QRectF(0.0, 0.0, 4.0, 4.0) }
    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {}
    deinit { print("gone") }
}
```

**1. Accepted.** Prints `gone`, `after`.

```cute
let scene = QGraphicsScene()
let dot = Dot()
scene.addItem(dot)
scene.removeItem(dot)
print("after")
```

**2. Accepted.** Prints `gone`, `true`.

```cute
let scene = QGraphicsScene()
let dot = Dot()
let seen: weak Dot? = dot
scene.addItem(dot)
scene.clear()
print("{seen == null}")
```

**3. Refused:** ``` `dot` was deleted by `removeItem`; keep the result to go on using it ```

```cute
let scene = QGraphicsScene()
let dot = Dot()
scene.addItem(dot)
scene.removeItem(dot)
print("{dot.n}")
```

**4. Accepted.** Prints `1`, `gone`.

```cute
let a = QGraphicsScene()
let b = QGraphicsScene()
let dot = Dot()
a.addItem(dot)
let back = a.removeItem(dot)!
b.addItem(back)
print("{b.items().size()}")
```

**5. Refused:** ``` `Box` is not a QObject, so it cannot have a `signal`; derive from `QGraphicsObject` or use a function field ```

```cute
object Box: QGraphicsRectItem {
    signal moved()
}
```

**6. Accepted.**

```cute
object Card: QGraphicsObject {
    prop title: String = ""
    signal opened()
    override fn boundingRect() -> QRectF { QRectF(0.0, 0.0, 80.0, 40.0) }
    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {
        painter.drawRect(boundingRect())
    }
}
```

**7. Refused:** ``` `QGraphicsItem` is not an interface; an object has one Qt base (`QGraphicsObject` is both) ```

```cute
object Both: QObject, QGraphicsItem {}
```

**8. Refused:** ``` `QGraphicsRectItem` cannot be `weak`: Qt creates such objects and nothing notices their deletion; declare a subclass ```

```cute
class Keep { var item: weak QGraphicsRectItem? = null }
```

**9. Accepted.** Prints `true`: `push` deleted an obsolete command.

```cute
object Nothing: QUndoCommand {
    override fn redo() { setObsolete(true) }
}
// in main
let stack = QUndoStack()
let command = Nothing()
let seen: weak Nothing? = command
stack.push(command)
print("{seen == null}")
```

**10. Refused:** ``` `QRunnable` cannot be a base type: a pool thread deletes it; use `await background` ```

```cute
object Work: QRunnable {
    override fn run() {}
}
```

**11. Accepted.** Prints `still 1`, `sent`, `gone`: the deletion waits for the handler to end.

```cute
object Closer: QGraphicsItem {
    var n: Int = 1
    override fn boundingRect() -> QRectF { QRectF(0.0, 0.0, 4.0, 4.0) }
    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {}
    override fn sceneEvent(event: QEvent) -> Bool {
        scene()?.removeItem(self)
        print("still {n}")
        true
    }
    deinit { print("gone") }
}
// in main
let scene = QGraphicsScene()
let item = Closer()
scene.addItem(item)
scene.sendEvent(item, QEvent(QEvent.User))
print("sent")
QCoreApplication.processEvents()
```

**12. Accepted.** Prints `7`.

```cute
object Row: QListWidgetItem {
    var id: Int = 0
    init(label: String, id: Int) {
        super.init(label)
        self.id = id
    }
}
// in main
let list = QListWidget()
list.addItem(Row("a", 7))
if let row = list.item(0)! as? Row { print("{row.id}") }
```

## The diagram's shape item

This replaces the group of path items built in `mirror.cute`. `outlineOf`, `textPath`, `penOf` and `brushOf` are the functions already there. The field is `element` because `shape` is a method of `QGraphicsItem`.

```cute
object ShapeItem: QGraphicsItem {
    private var element: Shape
    private var outline: QPainterPath = QPainterPath()
    private var words: QPainterPath = QPainterPath()

    init(element: Shape, measure: FontMeasure, @parent parent: QGraphicsItem? = null) {
        self.element = element
        show(element, measure)
    }

    fn show(next: Shape, measure: FontMeasure) {
        prepareGeometryChange()
        element = next
        let local = QRectF(0.0, 0.0, next.w, next.h)
        outline = outlineOf(next.kind, local)
        words = textPath(labelLines(next.text, next.style, local, measure), next.style)
        setPos(next.x, next.y)
        setZValue(Float(next.z))
        update()
    }

    override fn boundingRect() -> QRectF {
        let half = max(element.style.width, 1.0) / 2.0
        outline.boundingRect().united(words.boundingRect()).adjusted(-half, -half, half, half)
    }

    override fn paint(painter: QPainter, option: QStyleOptionGraphicsItem, widget: QWidget?) {
        painter.setPen(penOf(element.style))
        painter.setBrush(brushOf(element.style.fill))
        painter.drawPath(outline)
        if !element.style.ink.isEmpty() {
            painter.fillPath(words, brushOf(element.style.ink))
        }
    }
}
```

In `Mirror`, shapes and connectors get a map each (a `ConnectorItem` follows the same pattern):

```cute
private var shapes: [Int: weak ShapeItem?] = [:]

private fn discard(id: Int) {
    if let item = shapes[id] {
        scene.removeItem(item)          // ignored result: deleted here
    }
    shapes.remove(id)
}

private fn updateShape(shape: Shape) {
    if let item = shapes[shape.id] {
        item.show(shape, measure)       // no rebuild
        return
    }
    let item = ShapeItem(shape, measure)
    scene.addItem(item)
    shapes[shape.id] = item
    built += 1
}
```

`boundsOf(id)` becomes `shapes[id]?.sceneBoundingRect()` for shapes. The empty text item, the child path items, `deleteLater()` and the comparison that decided between moving and rebuilding a shape all go. `built` then counts items created, so tests that count rebuilds need to be checked.

## Differences from this design

What was built differs from the text above in these places.

- Programs 3 and 4 of step 2 use Qt's own items in its tests, because `Dot`
  needs step 5.
- Reparenting an item into another scene takes it out of its old scene first.
  Qt 6.10 crashes on the direct reparenting.
- The `parent` property of `QGraphicsObject` is not bound; `parentItem` is the
  owner of an item.
- A record stays until the destructor of the Qt base has run, marked as dying,
  and a lookup of a child asks its ancestors too.
- A QObject item is watched by a `cute::Listed` member and `destroyed`, not by
  `cute::Enroll` as a first base.
- An undo command made with a parent command is flagged as held, so nothing else
  deletes it.
- A method that hands back or moves an item cannot be taken as a function value.
- An item that Qt made is tied to its new owner when it is moved, so `clear()`
  of that owner ends the references to it.
- The check before and after a call that can drop table items looks only at what
  the call can delete, so filling a table takes linear time.
- That a base has a virtual destructor is a `static_assert` in the generated C++
  and not a fact of the bindings.
- Only a class directly over a Qt class has `cute::Retire`.
- `paint` takes its guard as `InItem(this, true)`. A parameter Qt passes as
  `const T *` arrives as `cute_c_name` and the method works on a copy.
- A list or map of `child` fields may hold items, so that an item class can keep
  its child items.
- Commands and layout items cannot be asked who has them, so each call that
  takes one is recorded, and a second one stops the program.
- An item handed back while any item method runs waits for the event loop, not
  only one that holds the running item: `itemChange` may remove the new parent
  that Qt is about to use.
- A `deinit` may not change the list, tree, table, model or stack that is
  deleting its item. While `clear()` runs, the records of the program's items
  stay, so that a pointer Qt still hands out reads as null.
- The calls that add to a list or a tree are marked `@drops` too, so that a
  `deinit` cannot make them while the same container deletes. A removal that
  returns false marks nothing as deleted.
- An override of `QLayout.addItem` counts the item as taken when it returns, so
  that it can pass the item on.
- Qt walks its list of the filters of an item while it calls them. A
  `sceneEventFilter` that takes itself or the watched item off that list, by
  removing an item or with `removeSceneEventFilter`, ends the walk: `cute::Filtering`
  makes it return `true`, so later filters are not asked and the item does not get
  the event. C++ of the program that does the same is not seen.
- While the `deinit` of an object runs because its parent deletes what it holds,
  that parent, and each one above it that does the same, reads as deleted:
  through a `weak` reference and through `parent`, `parentWidget`, `window` and
  `nativeParentWidget` (`cute::Dying`, `cute::Seen`). Qt's `QPointer` would
  still give the pointer to a widget whose own class is already destroyed. A
  handler of `destroyed` and a method of Qt that gives an ancestor by another
  name are not covered.
  Nor is the `deinit` of a class instance held by a child that has no `deinit`
  of its own: a `weak QWidget` there still reads the widget whose children are
  being deleted, which is still a `QWidget` then, though no longer of its
  subclass, and reads as deleted through a reference of the subclass.
- The diagram turns on mouse tracking in its view. The group of items it had
  before turned it on by accident.

