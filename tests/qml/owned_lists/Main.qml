import QtQuick
import Demo

Window {
    visible: false
    Component {
        id: factory
        Backend {}
    }
    property var backend: null
    property var kept: null

    Timer {
        interval: 0
        running: true
        onTriggered: {
            backend = factory.createObject(null)
            backend.rows()
            backend.byName()
            backend.make("qml")
            gc()
            second.start()
        }
    }
    Timer {
        id: second
        interval: 50
        onTriggered: {
            gc()
            backend.show(backend.rows())
            backend.say("by name " + backend.byName().first.name)
            backend.fromCute()
            gc()
            third.start()
        }
    }
    Timer {
        id: third
        interval: 50
        onTriggered: {
            gc()
            backend.show(backend.rows())
            kept = backend.taken()
            backend.show(kept)
            backend.say("left " + backend.rows().length)
            backend.destroy()
            last.start()
        }
    }
    Timer { id: last; interval: 50; onTriggered: { kept = null; gc(); end.start() } }
    Timer { id: end; interval: 50; onTriggered: Qt.quit() }
}
