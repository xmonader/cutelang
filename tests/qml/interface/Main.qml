import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onChanged: total => b.say("qml saw " + total)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.start()
            b.add("from qml")
            b.say("qml: " + b.count() + " " + b.all().join(","))
            b.report()
            Qt.quit()
        }
    }
}
