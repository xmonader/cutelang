---
title: Who deletes an object
summary: Owned values, children of a parent, and weak references.
---

Every object has one owner, which deletes it. A variable that receives a new
object owns it. An object created with `parent:` belongs to its parent. A `weak`
reference keeps nothing alive and reads `null` once the object is gone. `deinit`
runs when an object is deleted.

```cute
object Node: QObject {
    prop name: String = ""

    deinit {
        print("destroyed {name}")
    }
}

fn main() {
    var watcher: weak Node? = null
    {
        let root = Node(name: "root")
        let leaf = Node(name: "leaf", parent: root)
        watcher = leaf
        print("watching: {watcher != null}")
    }
    print("watching: {watcher != null}")
}
```

```output
watching: true
destroyed root
destroyed leaf
watching: false
```

A field that holds an object has to say which of these it is:

```cute error
object TaskList: QObject {
    prop count: Int = 0
}

object Board: QObject {
    var list: TaskList = TaskList()
}

fn main() {
    let b = Board()
}
```

```text
main.cute:6:9: error: object-typed field needs `owned`, `child` or `weak`
  6 |     var list: TaskList = TaskList()
    |         ^^^^
```

## Exercise

Give `Board` an `owned let` field for its list, and print the count.

```cute
object TaskList: QObject {
    prop count: Int = 0

    deinit {
        print("list deleted")
    }
}

object Board: QObject {
    owned let list: TaskList = TaskList()
}

fn main() {
    let b = Board()
    print("count {b.list.count}")
}
```

```output
count 0
list deleted
```
