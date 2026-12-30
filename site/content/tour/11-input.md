---
title: Text input and a list
summary: Named widgets are fields, and methods can read and change them.
---

A method of the window reads and changes the widgets by name. Here `add` takes
the text of the line edit, puts it in the list and clears the box. The counter
label is bound to a property.

```cute
import Qt.Widgets

object TaskWindow: QWidget {
    prop remaining: Int = 0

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
            }
            QLabel { text: "{remaining} left" }
        }
    }

    fn add() {
        let title = input.text.trimmed()
        if title.isEmpty() {
            return
        }
        list.addItem(title)
        input.clear()
        remaining += 1
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow()
    w.show()
    app.exec()
}
```

![A to-do window with two entries in the list and the line 2 left below it](../img/tour-input.png)

## Exercise

Add a Clear button that empties the list and sets the count back to zero.

```cute
import Qt.Widgets

object TaskWindow: QWidget {
    prop remaining: Int = 0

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
                QPushButton as clearButton {
                    text: "Clear"
                    on clicked { clear() }
                }
            }
            QListWidget as list {
            }
            QLabel { text: "{remaining} left" }
        }
    }

    fn add() {
        let title = input.text.trimmed()
        if title.isEmpty() {
            return
        }
        list.addItem(title)
        input.clear()
        remaining += 1
    }

    fn clear() {
        list.clear()
        remaining = 0
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = TaskWindow()
    w.show()
    app.exec()
}
```

![The to-do window after Clear, with an empty list and the line 0 left](../img/tour-input-2.png)
