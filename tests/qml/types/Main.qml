import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onDrawn: (image, keys, last) => say("qml drawn " + keys + " " + (last === null))
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.fromCute()
            b.say("-- qml")
            const i = b.draw(5)
            b.take(i, b.pix(i), b.icons(), b.shortcut())
            b.image = i
            b.pixmap = b.pix(i)
            b.icon = b.icons()
            b.keys = b.shortcut()
            b.images = [i, b.draw(6)]
            b.chosen = "Ctrl+A"
            b.say("props " + b.keys + " " + b.images.length + " " + b.chosen)
            b.takeAll(b.images, b.art())
            b.takeAll([b.image], b.art())
            b.take(b.image, b.pixmap, b.icon, b.keys)
            b.say("maybe " + (b.maybe(i) !== null) + " " + b.maybe(null))
            try { b.takeAll([1], b.art()) } catch (e) { b.say(e.message) }
            Qt.quit()
        }
    }
}
