---
title: Bindings
summary: A value in a tree that reads a property is kept up to date.
---

In a tree, `text: "Count: {count}"` is a binding. Cute sets the text again each
time `count` changes. The same holds for `enabled: count < 10`. A binding may
read properties, because they announce their changes.

```cute
import Qt.Widgets

object Counter: QWidget {
    prop count: Int = 0

    tree {
        QVBoxLayout {
            QLabel { text: "Count: {count}" }
            QPushButton as plus {
                text: "Increment"
                enabled: count < 3
                on clicked { count += 1 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = Counter()
    w.show()
    app.exec()
}
```

![The counter at 3, with the Increment button greyed out](../img/tour-binding.png)

No code tells the label or the button to update.

## Exercise

Add a Reset button that is enabled only when the count is above zero.

```cute
import Qt.Widgets

object Counter: QWidget {
    prop count: Int = 0

    tree {
        QVBoxLayout {
            QLabel { text: "Count: {count}" }
            QPushButton as plus {
                text: "Increment"
                enabled: count < 3
                on clicked { count += 1 }
            }
            QPushButton as reset {
                text: "Reset"
                enabled: count > 0
                on clicked { count = 0 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = Counter()
    w.show()
    app.exec()
}
```

![The counter at 1, with both Increment and Reset enabled](../img/tour-binding-2.png)
