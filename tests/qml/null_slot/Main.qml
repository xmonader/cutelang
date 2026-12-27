import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }
    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.start()
            b.adopt(null)
            Qt.quit()
        }
    }
}
