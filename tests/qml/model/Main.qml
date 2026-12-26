import QtQuick
import Demo

Window {
    visible: false

    TaskModel { id: m }
    Repeater {
        model: m
        delegate: Item {
            required property string title
            required property bool done
            Component.onCompleted: m.say(title + " " + done)
        }
    }
    Timer {
        interval: 0
        running: true
        onTriggered: {
            m.add("write", true)
            m.add("test", false)
            m.arithmetic()
            Qt.quit()
        }
    }
}
