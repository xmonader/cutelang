import QtQuick

Window {
    visible: false

    Timer {
        interval: 0
        running: true
        onTriggered: Qt.quit()
    }
}
