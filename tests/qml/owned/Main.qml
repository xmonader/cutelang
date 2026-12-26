import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }

    function use() {
        b.say("qml got " + b.make("made for qml").title)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            use()
            b.say("none: " + (b.maybe("") === null))
            b.dropped()
            b.adopt()
            b.say("qml reads " + b.document().title)
            gc()
            second.start()
        }
    }
    Timer {
        id: second
        interval: 50
        onTriggered: {
            gc()
            b.check()
            b.say("qml takes " + b.handOver().title)
            b.check()
            third.start()
        }
    }
    Timer { id: third; interval: 50; onTriggered: { gc(); last.start() } }
    Timer { id: last; interval: 50; onTriggered: { b.say("end"); Qt.quit() } }
}
