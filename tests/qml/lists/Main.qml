import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onPicked: rows => say("qml: " + rows.length + " " + rows[0].name)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.run()
            const rows = b.rows()
            b.say("from QML: " + b.names(rows) + ", " + b.names([rows[0]]))
            b.say("maybe: " + b.maybe([null, rows[0]])[0])
            b.say("count: " + b.count(b.byName(), [rows, []]))
            try { b.names([null]) } catch (e) { b.say(e.message) }
            b.picked([rows[0]])
            Qt.quit()
        }
    }
}
