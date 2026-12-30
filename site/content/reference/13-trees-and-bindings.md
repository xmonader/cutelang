---
title: Trees and bindings
summary: tree blocks, child names, bindings and what a binding may read.
---

## `tree`

```text
tree {
    Type as name {
        property: expression
        on signal(args) { }
        NestedType { }
    }
}
```

The root of a `tree` is `self`. An object has one `tree`. A nested object is
attached to its container by the method the container's bindings mark for it
(`QBoxLayout.addWidget`, `QMenu.addAction`); a layout nested directly in a
widget is installed with `setLayout`; anything else gets the container as Qt
parent. `as name` makes a field that can be read from outside and not
reassigned.

```cute
import Qt.Widgets

object VolumeBox: QWidget {
    prop level: Int = 50

    tree {
        QVBoxLayout {
            QSlider as slider {
                value: level
                on valueChanged(v) { level = v }
            }
            QLabel as label { text: "Volume {level}" }
            QPushButton as mute {
                text: "Mute"
                on clicked { level = 0 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let w = VolumeBox()
    print("{w.level} {w.label.text}")
    w.mute.click()
    print("{w.level} {w.label.text}")
    w.slider.value = 70
    print("{w.level} {w.label.text}")
    0
}
```

```output
50 Volume 50
0 Volume 0
70 Volume 70
```

```cute error
import Qt.Widgets

object W: QWidget {
    tree { QVBoxLayout { QLabel as title {} } }

    fn reset() { title = QLabel() }
}
```

```text
main.cute:6:18: error: `title` is created by the tree and cannot be reassigned
  6 |     fn reset() { title = QLabel() }
    |                  ^^^^^
```

## Bindings

`property: expression` sets a property. When the expression reads a `prop`, it
is re-evaluated whenever that `prop` changes. An expression that reads no
property is assigned once. Bindings start after `init`.

## What a binding may read

Every value it reads must have a change signal, and the path to it must keep
naming the same object.

```cute error
import Qt.Widgets

object W: QWidget {
    var count: Int = 0

    tree { QVBoxLayout { QLabel { text: "{count}" } } }
}
```

```text
main.cute:6:43: error: binding reads `count`, which has no change signal
  6 |     tree { QVBoxLayout { QLabel { text: "{count}" } } }
    |                                           ^^^^^
```

The steps of a path such as `app.store.remaining` may be a `child` field, an
`owned let` field that is not nullable, or a `child var` that no code assigns
again after `init`. A `var`, `weak` or nullable field is an error.

```cute error
import Qt.Widgets

object Store: QObject {
    prop remaining: Int = 0
}

object Window: QWidget {
    owned var store: Store = Store()

    tree {
        QLabel { text: "{store.remaining} left" }
    }
}
```

```text
main.cute:11:26: error: binding reads `store`, which has no change signal
  11 |         QLabel { text: "{store.remaining} left" }
     |                          ^^^^^
```

```cute
import Qt.Widgets

object Store: QObject {
    prop remaining: Int = 2
}

object Window: QWidget {
    owned let store: Store = Store()

    tree {
        QVBoxLayout {
            QLabel as status { text: "{store.remaining} left" }
        }
    }
}

fn main(args: [String]) {
    let app = QApplication(args)
    let w = Window()
    print(w.status.text)
    w.store.remaining = 1
    print(w.status.text)
}
```

```output
2 left
1 left
```

A binding also cannot call a function whose result has no signal for its
changes, create objects, pass an object to a function, or read a property of an
interface. A module does not see assignments that a module importing it makes.
