import QtQuick
import Demo

Window {
    visible: false
    Backend { id: b }
    Item { id: thing }

    function attempt(call) {
        try {
            call()
        } catch (e) {
            b.say(e.message)
        }
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            attempt(() => b.ints(["a"]))
            attempt(() => b.ints([1, null]))
            attempt(() => b.ints([1.5]))
            attempt(() => b.floats([true]))
            attempt(() => b.nested([[1], ["a"]]))
            attempt(() => b.points([{ x: 4 }]))
            attempt(() => b.items([b]))
            attempt(() => b.items([null]))
            attempt(() => b.point({ x: 4 }))
            attempt(() => b.number("a"))
            attempt(() => b.number(null))
            attempt(() => b.number(undefined))
            attempt(() => b.number(1.5))
            attempt(() => b.small(300))
            attempt(() => b.real("a"))
            attempt(() => b.flag("a"))
            attempt(() => b.text(null))
            attempt(() => b.text({}))
            attempt(() => b.color("a"))
            attempt(() => b.colors(["no such colour"]))
            attempt(() => b.maybe("a"))
            attempt(() => b.table({ a: "x" }))
            attempt(() => b.table([1]))
            attempt(() => b.result("a"))
            attempt(() => b.words([{}]))
            attempt(() => b.words("ab"))
            attempt(() => b.wide(-1, 0, 0, []))
            attempt(() => b.wide(0, 0, 0, [256]))
            attempt(() => b.align("nowhere", 1, []))
            attempt(() => b.align(1, 1, ["a"]))
            attempt(() => b.named({ a: { x: 4 } }))
            // Real values, also ones that came from Cute.
            b.say("-- accepted")
            b.ints([1, 2])
            b.ints(b.numbers())
            b.floats(b.numbers())
            b.nested([[1], []])
            b.points([b.one()])
            b.points(b.some())
            b.point(b.one())
            b.items([thing])
            b.holes([thing, null])
            b.number(7)
            b.number("12")
            b.small(-128)
            b.real(2)
            b.flag(false)
            b.text(3)
            b.text(Qt.resolvedUrl("file:///tmp/a"))
            b.color(1)
            b.colors(["red", Qt.rgba(0, 1, 0, 1)])
            b.maybe(null)
            b.maybe(3)
            b.table({ a: 1 })
            b.words(["x", "y"])
            b.wide(5, 6, 1.5, [255])
            b.align(Qt.AlignLeft, Qt.Vertical, [0, 1])
            b.named({ a: b.one() })
            b.json([1, "a", null, { k: 2 }])
            b.say("result " + b.result(6))
            b.origin = b.one()
            b.say("origin " + b.origin.x)
            b.origin = { x: 4 }
            b.say("origin " + b.origin.x)
            Qt.quit()
        }
    }
}
