import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onMoved: to => b.say("moved " + to.x + "," + to.y)
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.say("origin " + b.origin.x + "," + b.origin.y + " all " + b.all[0].x)
            const s = b.shape()
            b.say("shape " + s.label.text + " " + s.points[0].x + " " + s.color + " " + s.corner.y)
            b.say("optional " + s.note + " " + s.area + " map " + s.tags["a"])
            b.count(s.color, s.points, [3, 4])
            b.move(s.points[0])
            b.say("origin " + b.origin.x)
            Qt.quit()
        }
    }
}
