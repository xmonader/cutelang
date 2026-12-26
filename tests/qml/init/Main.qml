import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }
    Store { id: s }
    Parented { id: p }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.say("store " + s.path + " " + s.size + ", parented " + p.depth)
            b.say("needs " + b.needs().size)
            try {
                Qt.createQmlObject("import Demo\nNeeds {}", b)
            } catch (e) {
                b.say("refused: " + (e.message.indexOf("cannot be called without them") >= 0))
            }
            Qt.quit()
        }
    }
}
