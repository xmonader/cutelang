import QtQuick
import Counter

Window {
    visible: false

    Counter {
        id: counter
        step: 2
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            counter.increment()
            counter.increment()
            counter.reset()
            Qt.quit()
        }
    }
}
