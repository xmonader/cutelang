---
title: Object trees and bindings
summary: A tree block builds widgets and keeps their values in step with properties.
---

A `tree` block in an object creates its children. A nested block attaches to the
block around it: a widget is added to its layout, a layout is installed in its
widget, and other objects get a parent. `as name` turns a child into a field.

An expression on the right of `name:` is a binding when it reads a property. It
is evaluated again each time the property changes. The object that the path
names has to stay the same, so a binding may go through `child` and `owned let`
fields, such as `store.remaining` below. A path through a `var`, `weak` or
nullable field is a compile error.

```cute
import Qt.Widgets

object Basket: QObject {
    prop count: Int = 0
}

object Shop: QWidget {
    owned let basket: Basket = Basket()

    tree {
        QVBoxLayout {
            QLabel { text: "{basket.count} in the basket" }
            QPushButton {
                text: "Add one"
                on clicked { basket.count += 1 }
            }
            QPushButton {
                text: "Empty the basket"
                enabled: basket.count > 0
                on clicked { basket.count = 0 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = Shop()
    w.show()
    app.exec()
}
```

![A window with the line 2 in the basket, a button Add one and an enabled button Empty the basket](../img/feature-bindings.png)

A binding through a variable field is refused:

```cute error
import Qt.Widgets

object Basket: QObject {
    prop count: Int = 0
}

object Shop: QWidget {
    owned var basket: Basket = Basket()

    tree {
        QVBoxLayout {
            QLabel { text: "{basket.count} in the basket" }
        }
    }
}

fn main() { }
```

```text
main.cute:12:30: error: binding reads `basket`, which has no change signal
  12 |             QLabel { text: "{basket.count} in the basket" }
     |                              ^^^^^^
```
