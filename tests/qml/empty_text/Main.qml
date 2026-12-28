import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.defaults()
            b.say("")
            b.say(b.name)
            b.label = ""
            b.words = [""]
            console.log("qml sees", JSON.stringify(b.name), JSON.stringify(b.hint))
            Qt.quit()
        }
    }
}
