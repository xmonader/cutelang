import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.say(b.node().name + " " + b.current.name + " " + b.leaf)
            b.say("owner " + (b.node().owner === b) + " " + (b.node().backend(b) === b))
            b.say("pick " + b.pick().node.name + " " + b.nodes().length)
            b.take(b.node())
            Qt.quit()
        }
    }
}
