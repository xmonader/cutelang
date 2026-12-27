import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onPlain: n => say("qml plain " + n)
        // The arguments 1 and 20 ask a QML handler to emit again: 1 by way of
        // QML, 20 by way of Cute.
        onGot: n => {
            say("qml got " + n)
            if (n === 1) got(2)
            if (n === 20) send(21)
        }
    }
    // Its Cute handlers run for what `b` passes on to it, also what comes
    // from the Cute code of `b`.
    Backend {
        id: other
        onGot: n => b.say("other: qml got " + n)
    }
    property QtObject probe: null
    Connections {
        target: probe
        function onPing(n) { b.say("qml ping " + n) }
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.got.connect(n => b.say("js got " + n))
            b.say("-- a signal with one form")
            b.sendPlain(0)
            b.say("-- Cute emits, QML emits again")
            b.send(1)
            b.say("-- QML emits, QML emits again")
            b.got(1)
            b.say("-- Cute emits, Cute emits again")
            b.send(10)
            b.say("-- QML emits, Cute emits again")
            b.got(10)
            b.say("-- Cute emits, QML asks Cute to emit again")
            b.send(20)
            b.say("-- QML emits, QML asks Cute to emit again")
            b.got(20)
            b.say("-- one signal connected to another object's")
            b.got.connect(other.got)
            b.send(3)
            b.got(4)
            b.got.disconnect(other.got)
            b.say("-- a Cute handler deletes the sender, Cute emits")
            probe = b.make()
            b.ping(9)
            b.ping(9)
            b.say("-- a Cute handler deletes the sender, QML emits")
            probe = b.make()
            probe.ping(9)
            b.ping(9)
            Qt.quit()
        }
    }
}
