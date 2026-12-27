import QtQuick
import Demo

Window {
    visible: false
    property var kept

    Backend {
        id: b
        onMany: (ints, dims, items, dim, s, n, on, none) => {
            // A handler of QML gets what was emitted, also what is refused.
            if (items.length === 0)
                return
            kept = dim
            say(["qml many", ints.length, ints[1], dims.length, dims[0].w, items[0].name, dim.w,
                s + 1, n + 1, on === true, none].join(" "))
        }
    }

    function run(name, call) {
        try {
            call()
        } catch (e) {
            b.say(name + ": " + e.message)
        }
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.start()
            run("strings", () => b.nums(["x"], 2))
            run("fraction", () => b.nums([1.5], 2))
            run("string", () => b.nums("12", null))
            run("good", () => b.nums([1, 2, 3], 2))
            run("wide", () => b.many([1], [], [], kept, "s", 300, true, null))
            run("fraction", () => b.many([1], [], [], kept, "s", 1.5, true, null))
            run("struct", () => b.many([1], [], [], null, "s", 1, true, null))
            Qt.quit()
        }
    }
}
