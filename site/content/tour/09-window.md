---
title: A first window
summary: A tree block describes widgets as nested blocks.
---

A `tree` block describes a window as nested blocks: layouts and the widgets
inside them. `name: value` sets a Qt property, and `on clicked { ... }` handles
a signal. The widgets are children of the window, so it deletes them.

Link `Qt6::Widgets` for programs that import `Qt.Widgets`.

```cute
import Qt.Widgets

object Greeter: QWidget {
    tree {
        QVBoxLayout {
            QLabel as message { text: "Press the button" }
            QPushButton as button {
                text: "Greet"
                on clicked { message.text = "Hello from Cute" }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = Greeter()
    w.show()
    app.exec()
}
```

![The window after the button was pressed: a label reading Hello from Cute above a Greet button](../img/tour-window.png)

`as message` gives the widget a name, which becomes a field of the object.

## Exercise

Add a second button that puts the first text back.

```cute
import Qt.Widgets

object Greeter: QWidget {
    tree {
        QVBoxLayout {
            QLabel as message { text: "Press the button" }
            QPushButton as button {
                text: "Greet"
                on clicked { message.text = "Hello from Cute" }
            }
            QPushButton as reset {
                text: "Reset"
                on clicked { message.text = "Press the button" }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = Greeter()
    w.show()
    app.exec()
}
```

![The window with a label and two buttons, Greet and Reset](../img/tour-window-2.png)
