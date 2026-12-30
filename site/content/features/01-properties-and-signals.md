---
title: Properties and signals
summary: prop, signal and on are syntax; the compiler writes the Q_OBJECT code.
---

An `object` derives from a Qt class. `prop` declares a property with a getter, a
setter and a `nameChanged` signal that is emitted only when the value changes.
`signal` declares a signal, and calling it emits it. There are no macros to
write and `moc` runs as part of the CMake build.

`on name(args) { ... }` inside an object handles its own signal. `on
obj.signal(args) { ... }` elsewhere handles another object's signal and ends
when that object is deleted. `.connect(closure)` returns a `Connection` that you
can disconnect.

```cute
object Thermostat: QObject {
    prop target: Float = 20.0
    prop current: Float = 18.0
    prop heating: Bool = false

    signal reached(temp: Float)

    fn tick() {
        if current < target {
            current += 1.0
        }
        if current >= target {
            reached(current)
        }
    }

    on currentChanged {
        heating = current < target
    }
}

fn main() {
    let t = Thermostat()
    on t.reached(temp) {
        print("reached {temp}")
    }
    let link = t.heatingChanged.connect(|| print("heating is {t.heating}"))

    t.tick()
    t.tick()
    link.disconnect()
    t.target = 22.0
    t.tick()
    t.tick()
    print("heating {t.heating}")
}
```

```output
heating is true
heating is false
reached 20
reached 22
heating false
```

In the generated C++ a property is a `Q_PROPERTY` and a signal is a member under
`Q_SIGNALS`, so C++ and QML see them like any other. The rules for connections,
including what a closure may capture, are in
[SYNTAX.md](https://github.com/xmonader/cutelang/blob/master/docs/SYNTAX.md).
