import QtQuick
import Demo
import Gadgets

Window {
    visible: false
    Backend {
        id: b
    }
    Clock {
        id: clock
    }
    Connections {
        target: b.item
        function onMoved(to) { b.say("moved " + to.x + "," + to.y) }
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.say("origin " + b.origin.x + " at " + b.item.at.y + " hour " + clock.hour)
            b.say(b.item.label(null) + ", " + b.item.label(3))
            b.say(b.other.label(4) + " color " + b.item.color())
            b.item.move(b.origin)
            b.say("now " + b.item.at.x)
            Qt.quit()
        }
    }
}
