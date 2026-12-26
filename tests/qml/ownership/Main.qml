import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }
    Component { id: maker; Note { title: "from qml" } }

    function peek() {
        b.say("qml reads " + b.current().title + ", " + b.viaSlot().title + ", " + b.document().title)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.say("none yet: " + (b.document() === null))
            b.open()
            peek()
            // Made by QML, so still collected after a trip through Cute.
            b.say("same: " + b.same(maker.createObject(null)).title)
            gc()
            later.start()
        }
    }
    Timer { id: later; interval: 50; onTriggered: { gc(); last.start() } }
    Timer { id: last; interval: 50; onTriggered: { b.check(); peek(); Qt.quit() } }
}
