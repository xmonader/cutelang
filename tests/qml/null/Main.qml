import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }
    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.label(b.current())
            b.label(null)
            Qt.quit()
        }
    }
}
