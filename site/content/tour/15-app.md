---
title: The finished app
summary: The to-do list as one program that keeps its tasks between runs.
---

This program joins the earlier steps. `TaskStore` owns the data and the file.
The window takes over the store (`owned`), refreshes its list when the store
sends `changed`, and binds its status line to two properties.

```cute
import Qt.Widgets

struct Task {
    title: String
    done: Bool = false

    fn label() -> String {
        if done { "[x] {title}" } else { "[ ] {title}" }
    }
}

object TaskStore: QObject {
    prop remaining: Int = 0
    prop finished: Int = 0
    signal changed()
    let path: String
    var tasks: [Task] = []

    init(path: String) {
        self.path = path
        load()
    }

    fn add(name: String) {
        var title = name
        title.replace("\n", " ")
        title.replace("|", "/")     // `|` separates title and state in the file
        tasks.append(Task(title: title))
        commit()
    }

    fn complete(index: Int) {
        tasks[index].done = true
        commit()
    }

    fn count() {
        remaining = tasks.filter(|t| !t.done).size()
        finished = tasks.size() - remaining
    }

    fn commit() {
        count()
        if !save() {
            print("could not save {path}")
        }
        changed()
    }

    fn save() -> Bool {
        let file = QSaveFile(path)
        if !file.open(QIODevice.WriteOnly | QIODevice.Text) {
            return false
        }
        var text = ""
        for t in tasks {
            let state = if t.done { "done" } else { "open" }
            text += "{t.title}|{state}\n"
        }
        file.write(text.toUtf8())
        file.commit()
    }

    fn load() {
        let file = QFile(path)
        if !file.open(QIODevice.ReadOnly | QIODevice.Text) {
            return          // no file yet
        }
        for line in String.fromUtf8(file.readAll()).split("\n", Qt.SkipEmptyParts) {
            let parts = line.split("|")
            if parts.size() == 2 {
                tasks.append(Task(title: parts[0], done: parts[1] == "done"))
            }
        }
        count()
    }
}

object TaskWindow: QWidget {
    owned let store: TaskStore

    tree {
        QVBoxLayout {
            QHBoxLayout {
                QLineEdit as input {
                    placeholderText: "What needs doing?"
                    on returnPressed { add() }
                }
                QPushButton as addButton {
                    text: "Add"
                    on clicked { add() }
                }
            }
            QListWidget as list {
                on itemDoubleClicked(item) { store.complete(list.row(item)) }
            }
            QLabel { text: "{store.remaining} left, {store.finished} done" }
        }
    }

    init(store: owned TaskStore) {
        self.store = store
        on self.store.changed { refresh() }
        refresh()
    }

    fn refresh() {
        list.clear()
        for t in store.tasks {
            list.addItem(t.label())
        }
    }

    fn add() {
        let title = input.text.trimmed()
        if title.isEmpty() {
            return
        }
        store.add(title)
        input.clear()
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow(store: TaskStore(path: "todo.txt"))
    w.show()
    app.exec()
}
```

![The finished to-do app with four tasks, two of them marked done](../img/tour-app.png)

Double-click a task to mark it done. The tasks are in `todo.txt` in the folder
the program runs in.

## Exercise

Show the number of tasks in the window title. The window title is the property
`windowTitle`. Set it in the method that fills the list.

```cute
import Qt.Widgets

object TaskWindow: QWidget {
    var titles: [String] = ["buy milk", "call Sam"]

    tree {
        QVBoxLayout {
            QListWidget as list { }
        }
    }

    init() {
        refresh()
    }

    fn refresh() {
        list.clear()
        for t in titles {
            list.addItem(t)
        }
        windowTitle = "To do ({titles.size()})"
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow()
    print(w.windowTitle)
    return 0
}
```

```output
To do (2)
```
