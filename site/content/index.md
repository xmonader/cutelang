---
title: Qt programs with less to get wrong
summary: Cute is a small language for Qt 6 that compiles to C++20, with properties, object trees, bindings, null safety and ownership checks.
---

<p class="lead">Cute is a small language for Qt 6. Objects, properties, signals, object trees and bindings are part of the syntax, the compiler checks null safety and who owns each object, and the output is C++20 that CMake builds with Qt.</p>

<div class="hero">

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

![The window of this program: a label reading Count: 3 above an Increment button that is greyed out](img/tour-binding.png)

</div>

The picture is this program after three clicks. The label follows `count`, and
the button disables itself. No code tells either of them to update.

<div class="notice">

Cute is alpha software. It runs on Linux only, has been tested with Qt 6.10.2,
GCC 15 and Clang 21, and the language may still change. Do not use it for
production work.

</div>

Start with the [tour](tour/01-hello.md), or [install it](install.md) first. The
[reference](reference/index.md) has the exact rules.
