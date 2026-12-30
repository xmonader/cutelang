---
title: Collections
summary: Lists, maps and sets, their methods, ownership of elements, and what stops the program.
---

## Lists

`[T]` keeps order and allows repeats. `[1, 2]` is a literal; `[]` needs a type
from the context.

| Method | Effect |
|--------|--------|
| `size()`, `length()`, `count()`, `isEmpty()` | size |
| `xs[i]` | the element; stops outside the list |
| `value(i)`, `first()`, `last()` | the element or `null` |
| `append`, `prepend`, `insert(i, x)`, `replace(i, x)` | add or replace |
| `removeAt(i)`, `removeOne(x)`, `removeAll(x)`, `clear()` | remove |
| `removeFirst()`, `removeLast()` | remove; stop on an empty list |
| `takeAt(i)`, `takeFirst()`, `takeLast()` | remove and give the element |
| `move(a, b)`, `swapItemsAt(a, b)` | reorder |
| `sort(\|a, b\| less)`, `removeIf(\|x\| test)` | change in place |
| `contains`, `indexOf`, `lastIndexOf`, `startsWith`, `endsWith`, `mid` | search |
| `map`, `filter`, `sorted`, `reversed` | a new list |

A comparator or test that changes the list stops the program. `map`, `filter`
and `sorted` work on the collection as it was when they were called. `[String]`
also has the `QStringList` methods, such as `join`.

```cute
fn main() {
    var xs = [3, 1, 2]
    xs.append(5)
    xs.prepend(9)
    print("{xs.size()} {xs.first() ?? 0} {xs.value(10) == null}")
    xs.sort(|a, b| a < b)
    xs.removeIf(|x| x > 4)
    print(xs.map(|x| "{x}").join(" "))
    print("{xs.filter(|x| x % 2 == 1).size()} {xs.contains(2)}")
}
```

```output
5 9 true
1 2 3
2 true
```

```cute
fn main() {
    let xs = [1, 2]
    print("{xs[5]}")
}
```

```text
cute: index 5 is outside a list of 2
```

```cute
fn main() {
    var xs: [Int] = []
    xs.removeFirst()
}
```

```text
cute: `removeFirst` on an empty list
```

## Maps

`[K: V]` is a hash map. `m[k]` is `V?`, `null` for a missing key. `m[k] = v`
and `insert(k, v)` store, `remove(k)` deletes, `value(k, default)` reads with a
fallback. `keys()`, `values()`, `contains(k)`, `size()`, `isEmpty()` and
`clear()` are there too. The order of `keys()` and `values()` is not fixed.

```cute
fn main() {
    var ages: [String: Int] = ["Ada": 36]
    ages["Grace"] = 85
    print("{ages["Ada"] ?? 0} {ages.value("Linus", 9)} {ages.size()}")
    print(ages.keys().sorted().join(","))
}
```

```output
36 9 2
Ada,Grace
```

A key is a number that is not a `Float`, a `String`, a `Bool`, an enum, a
struct of such values, or another type with a hash.

```cute error
fn main() {
    let weights: [Float: Int] = [:]
}
```

```text
main.cute:2:19: error: `Float` cannot be a map key or set element
  2 |     let weights: [Float: Int] = [:]
    |                   ^^^^^
```

## Sets

`Set<T>` keeps each value once. An empty set is written `[]` where a `Set<T>` is
expected. It has `insert`, `remove`, `contains`, `values()`, `size()`,
`isEmpty()`, `unite`, `intersect`, `subtract` and `clear`.

```cute
fn main() {
    var seen: Set<Int> = [1, 2]
    seen.insert(2)
    seen.unite([3])
    print("{seen.size()} {seen.contains(3)}")
}
```

```output
3 true
```

## Containers of objects

A list, set, map or generic class of objects is checked at run time.

| Type | A deleted element |
|------|-------------------|
| `[T]` | reading it stops the program; `for` over the list stops there too |
| `[weak T?]`, `[T?]` | reads `null` and keeps its place; `live()` gives the others |

`first()`, `last()` and `takeFirst()` give `null` for a deleted element. `size`,
`contains`, `indexOf`, `==` and the removing methods never stop, and
`removeAll(null)` drops the deleted elements of a weak list. A list that borrows
objects cannot be a field.

```cute
object Item: QObject {
    prop n: Int = 1
}

fn main() {
    var all: [owned Item] = [Item(), Item()]
    let weakly: [weak Item?] = [all[0], all[1]]
    all.removeFirst()
    print("{weakly.size()} {weakly.live().size()} {weakly[0] == null}")
}
```

```output
2 1 true
```

```cute error
object Item: QObject {}

object Window: QObject {
    var items: [Item] = []
}
```

```text
main.cute:4:16: error: a field cannot keep borrowed objects in a container; use `owned`, `child` or `weak` elements
  4 |     var items: [Item] = []
    |                ^^^^^^
```

## Containers that own

`[owned T]` and `[K: owned T]` delete what they hold. What goes in is a new
object, an `owned` variable or what a removing call gave. Everything read from
such a list is borrowed. An owned list is not copied: naming it where an
`[owned T]` is expected moves it. It converts to `[T]`, a look at the elements
it had at that moment.

| Call on `[owned T]` | Effect |
|---------------------|--------|
| `append(o)`, `prepend(o)`, `insert(i, o)` | moves `o` in |
| `takeAt(i)`, `takeFirst()`, `takeLast()`, `takeAll()` | gives to the caller |
| `removeAt`, `removeFirst`, `removeLast`, `removeOne`, `removeIf`, `clear`, `xs[i] = o` | delete |
| `replace(i, o)` | returns the old element, owned |
| `removeLater(i)` | `deleteLater()`, for an element that is running |

`[K: owned T]` has `m[k]`, `insert`, `m[k] = o` (deletes the old value),
`remove`, `take` (gives the object), `clear`, `contains`, `keys`, `values` and
`size`. A `deinit` runs after the list was changed, and may read it.

```cute
object Item: QObject {
    prop name: String = ""
    deinit { print("gone {name}") }
}

object Shelf: QObject {
    var items: [owned Item] = []

    fn add(name: String) { items.append(Item(name: name)) }
}

fn main() {
    let shelf = Shelf()
    shelf.add("apple")
    shelf.add("pear")
    let taken = shelf.items.takeFirst()!
    print("took {taken.name}, left {shelf.items.size()}")
}
```

```output
took apple, left 1
gone apple
gone pear
```

`[child T]` holds objects whose parent is the object that holds the field. Only
that object adds to it, with objects made with `parent: self`; anyone may read
and remove, and removing does not delete. A `struct`, `prop`, signal parameter,
type argument, set, or list inside a list cannot own objects.

## Changing an element

A field of a struct in a list is changed in place through `xs[i].field = v`, and
of a map value through `m[k]!.field = v`. A method that changes a struct works
on the element it is called on.
