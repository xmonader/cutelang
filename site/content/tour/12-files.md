---
title: Saving to a file
summary: A store object that writes with QSaveFile and reads with QFile.
---

The tasks move into a `TaskStore` object. It reads the file when it is created
and writes it after each change. `QSaveFile` replaces the old file only when
`commit()` succeeds. `init` sets up a new object, and `self.path` names the field.

```cute
object TaskStore: QObject {
    prop remaining: Int = 0
    let path: String
    var tasks: [String] = []

    init(path: String) {
        self.path = path
        load()
    }

    fn add(title: String) {
        tasks.append(title)
        remaining = tasks.size()
        if !save() {
            print("could not save")
        }
    }

    fn save() -> Bool {
        let file = QSaveFile(path)
        if !file.open(QIODevice.WriteOnly | QIODevice.Text) {
            return false
        }
        file.write(tasks.join("\n").toUtf8())
        file.commit()
    }

    fn load() {
        let file = QFile(path)
        if !file.open(QIODevice.ReadOnly | QIODevice.Text) {
            return
        }
        tasks = String.fromUtf8(file.readAll()).split("\n", Qt.SkipEmptyParts)
        remaining = tasks.size()
    }
}

fn main() {
    QFile.remove("tasks.txt")
    let store = TaskStore(path: "tasks.txt")
    store.add("buy milk")
    store.add("write report")

    let again = TaskStore(path: "tasks.txt")
    print("{again.remaining} tasks read back: {again.tasks.join(", ")}")
}
```

```output
2 tasks read back: buy milk, write report
```

The first line of `main` deletes the file of an earlier run.

## Exercise

A title with a line break would be read back as two tasks. Replace line breaks
with spaces before storing the title.

```cute
object TaskStore: QObject {
    var tasks: [String] = []

    fn add(name: String) {
        var title = name
        title.replace("\n", " ")
        tasks.append(title)
    }
}

fn main() {
    let store = TaskStore()
    store.add("tea\nand coffee")
    print("{store.tasks.size()} task: {store.tasks[0]}")
}
```

```output
1 task: tea and coffee
```
