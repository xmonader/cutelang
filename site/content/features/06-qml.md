---
title: QML
summary: A Cute object marked @qml can be created and used from QML.
---

Mark an object `@qml` and QML can create it, read its properties, connect to its
signals and call its `@invokable` methods. The compiler checks that each type in
that interface is one QML can use, and a value from QML that does not fit a
parameter is a JavaScript error, so the method does not run.

The Cute side of `examples/09-qml-counter`:

```cute
import Qt.Quick

@qml
object Counter: QObject {
    prop value: Int = 0
    prop step: Int = 1

    @invokable fn increment() {
        value += step
    }

    @invokable fn reset() {
        value = 0
    }

    on valueChanged {
        print("value = {value}")
    }
}

fn main(args: [String]) -> Int {
    let app = QGuiApplication(args)
    let engine = QQmlApplicationEngine()
    engine.loadFromModule("Counter", "Main")
    app.exec()
}
```

The QML side:

```qml
import QtQuick
import Counter

Window {
    visible: false

    Counter {
        id: counter
        step: 2
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            counter.increment()
            counter.increment()
            counter.reset()
            Qt.quit()
        }
    }
}
```

The `CMakeLists.txt` uses Qt's own `qt_add_qml_module`:

```cmake
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick)
qt_standard_project_setup(REQUIRES 6.5)
qt_add_executable(qml_counter)
cute_target_sources(qml_counter main.cute counter.cute)
qt_add_qml_module(qml_counter URI Counter VERSION 1.0 QML_FILES Main.qml)
target_link_libraries(qml_counter PRIVATE Qt6::Quick)
```

The program prints `value = 2`, `value = 4` and `value = 0`, the expected output
of the example. The [habit tracker](../apps/10-habits.md) is a larger program with
a QML window.

A method that QML calls cannot take an `owned` parameter, since QML keeps what it
passes:

```cute error
import Qt.Quick

@qml
object Backend: QObject {
    @invokable fn take(item: owned QObject) {
        print("took")
    }
}

fn main() { }
```

```text
main.cute:5:19: error: parameter `item` of `Backend.take` has the type `owned QObject`, which QML cannot use; QML keeps what it passes, so take a borrowed `T`
  5 |     @invokable fn take(item: owned QObject) {
    |                   ^^^^
```
