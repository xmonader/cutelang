import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }
    // Not `Item`, which is the type of this program here.
    Rectangle {
        id: holder
        property list<QtObject> things: [QtObject {}, QtObject {}, QtObject {}]
        Rectangle {}
        Rectangle {}
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            b.fromCute()
            b.say("-- qml")
            b.say(b.describe(5, { x: 1, y: 2 }))
            b.say(b.describe(null, {}))
            b.say(b.ping())
            b.say(b.plain(3) + ", " + b.plain(undefined))
            b.say("twice " + b.twice(4) + " " + b.twice(null))
            b.say("find " + b.find("four") + " " + b.find(null))
            b.say("count " + JSON.stringify(b.count(["x", "y", "x"])))
            const p = b.move(null)
            const q = b.move(b.move(null) ?? undefined)
            b.say("move " + p + " " + q)
            const made = b.make("q")
            b.say("make " + made.name + " " + b.make(null).name + " " + b.maybe(null) + " " + b.maybe("z").name)
            const got = b.pick(made, "lbl")
            gc()
            b.say("kept " + got.name + " " + b.pick(got, null).name)
            b.say("sum " + b.sum([1, 2, 3], [made, null]))
            b.say("lists " + b.objects(holder.children) + " " + b.objects(holder.things))
            b.say("sparse " + b.sparse([null, holder]) + " " + b.sparse(null))
            b.store("from qml")
            b.say(b.log)
            b.store(null)
            b.say(b.log)
            b.objectName = "renamed"
            b.say(b.log)
            Qt.quit()
        }
    }
}
