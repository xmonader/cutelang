---
title: Ownership and null safety
summary: Each object has one owner, and a value that may be null has a type that says so.
---

## Who deletes what

| Written as | Who deletes the object |
|---|---|
| a variable or field marked `owned` | the variable or field, when it goes away |
| `parent: x`, or a `child` field | the parent |
| `weak` | nobody here; the reference reads `null` afterwards |
| none of these | nobody here; the name borrows the object |

Lists and maps of objects can own them too: `[owned Item]`. The compiler follows
who owns a value along each path and refuses a use after a move, a new object
with no owner, and a borrow that outlives what it borrows. References to objects
are also checked while the program runs: using a deleted object stops the
program with a message. Some cases are not caught, mostly objects that Qt
deletes on its own, and
[DESIGN.md](https://github.com/xmonader/cutelang/blob/master/docs/DESIGN.md)
lists them.

```cute
object Item: QObject {
    prop name: String = ""

    deinit {
        print("gone {name}")
    }
}

object Shelf: QObject {
    var items: [owned Item] = []

    fn add(name: String) {
        items.append(Item(name: name))
    }
}

fn main() {
    let shelf = Shelf()
    shelf.add("apple")
    shelf.add("pear")

    let taken = shelf.items.takeFirst()!
    print("took {taken.name}")
}
```

```output
took apple
gone apple
gone pear
```

Giving an object away and then using it does not compile:

```cute error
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
}
```

```text
main.cute:10:17: error: `s` was moved and can no longer be used
  10 |         print("{s.count}")
     |                 ^
```

## Null

A type is not nullable unless it ends in `?`. `?.` reads a member or gives
`null`, `??` supplies a value, `if let` runs a block when there is a value, and
`!` asserts that there is one and stops the program otherwise.

```cute
fn firstWord(text: String) -> String? {
    let words = text.split(" ", Qt.SkipEmptyParts)
    if words.isEmpty() {
        return null
    }
    words[0]
}

fn main() {
    print(firstWord("buy milk") ?? "nothing")
    print(firstWord("") ?? "nothing")
    let size = firstWord("")?.size()
    print("{size ?? 0}")
}
```

```output
buy
nothing
0
```
