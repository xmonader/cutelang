---
title: Objects, properties and signals
summary: An object is a QObject, and a prop announces its changes.
---

An `object` derives from a Qt class. A `prop` is a property: assigning it emits
`nameChanged` when the value differs. A `signal` is sent by calling it. `on`
attaches a handler.

```cute
object TaskList: QObject {
    prop count: Int = 0
    signal added(title: String)

    fn add(title: String) {
        count += 1
        added(title)
    }
}

fn main() {
    let list = TaskList()
    on list.added(title) {
        print("added: {title}")
    }
    on list.countChanged {
        print("count is now {list.count}")
    }
    list.add("buy milk")
    list.add("write report")
}
```

```output
count is now 1
added: buy milk
count is now 2
added: write report
```

The count changes before `added` is sent, so `countChanged` prints first. More
in [properties and signals](../features/01-properties-and-signals.md).

## Exercise

Add a signal `emptied` that `clear()` sends, and print a line from its handler.

```cute
object TaskList: QObject {
    prop count: Int = 0
    signal emptied()

    fn clear() {
        count = 0
        emptied()
    }
}

fn main() {
    let list = TaskList()
    on list.emptied {
        print("the list is empty, count {list.count}")
    }
    list.count = 2
    list.clear()
}
```

```output
the list is empty, count 0
```
