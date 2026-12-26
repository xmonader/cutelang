import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onFound: (at, seen, tag) => say("qml: " + at + " " + (at === null) + " " + JSON.stringify(seen) + " " + tag)
        onChosen: c => say("qml chosen " + c)
        onDone: label => say("qml done: " + label + ", heard " + heard)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.start()
            b.run()
            b.say("-- emitted by QML")
            b.found(7, { a: 1, b: 2 }, "js")
            b.found(null, {}, "js null")
            try { b.found("x", {}, "bad") } catch (e) { b.say(e.message) }
            b.done("js")
            b.say("-- from Cute again")
            b.find(2)
            b.choose()
            b.chosen(null)
            Qt.quit()
        }
    }
}
