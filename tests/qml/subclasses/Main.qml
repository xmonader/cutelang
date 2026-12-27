import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }

    function run(name, call) {
        try {
            b.say(name + " = " + call())
        } catch (e) {
            b.say(name + ": " + e.message)
        }
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            const shape = b.shape()
            run("name", () => shape.name)
            run("kind", () => shape.kind)
            run("radius", () => shape.radius)
            run("write", () => { shape.radius = 9; return shape.radius })
            run("dims", () => JSON.stringify(shape.dims))
            run("resize", () => { shape.resize({ b: 2 }); return JSON.stringify(shape.dims) })
            run("dim", () => shape.dim.w)
            run("grew", () => { shape.grew(null); shape.grew(3); return "done" })
            Qt.quit()
        }
    }
}
