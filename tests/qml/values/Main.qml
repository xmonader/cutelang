import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }

    function show() {
        b.say("qml " + b.selected + " " + b.label + " " + JSON.stringify(b.scores) + " " + b.hidden)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            show()
            b.say("is null " + (b.selected === null) + " " + (b.label === null) + " " + (b.when === null))
            b.pick()
            show()
            b.selected = 9
            b.label = null
            b.scores = { a: 5, b: 6 }
            b.selected = 9
            show()
            // Not a number: refused with a warning, and nothing changes.
            b.selected = "many"
            b.scores = { a: "many" }
            b.selected = null
            show()
            Qt.quit()
        }
    }
}
