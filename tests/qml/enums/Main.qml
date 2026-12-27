import QtQuick
import Demo

Window {
    visible: false
    Backend {
        id: b
        onChose: k => say("qml chose " + k)
        onSome: ks => say("qml some " + ks.length)
    }

    function run(name, call) {
        try {
            const result = call()
            if (result !== undefined) b.say(name + " = " + result)
        } catch (e) {
            b.say(name + ": " + e.message)
        }
    }

    Timer {
        interval: 0
        running: true
        onTriggered: {
            run("label 7", () => b.label(7))
            run("label -1", () => b.label(-1))
            run("label 1.5", () => b.label(1.5))
            run("label true", () => b.label(true))
            run("label 2", () => b.label(2))
            run("maybe 3", () => b.maybeKind(3))
            run("maybe null", () => b.maybeKind(null))
            run("kinds", () => b.kinds([0, 99]))
            run("nested", () => b.nested([[0], [1.5]]))
            run("named", () => b.named({ a: 3 }))
            run("good", () => { b.kinds([0, 2]); b.nested([[1]]); b.named({ a: 1 }) })
            run("pick 7", () => b.pick(7))
            run("pick 2", () => b.pick(2))

            // Signal arguments: handlers of Cute do not run.
            run("chose 7", () => b.chose(7))
            run("chose 2", () => b.chose(2))
            run("some", () => b.some([1, -1]))
            run("some good", () => b.some([1, 1]))

            // Writes leave the value alone and warn.
            run("kind", () => { b.kind = 2; b.kind = 7; b.kind = 1.5; return b.kind })
            run("maybe", () => { b.maybe = 1; b.maybe = 7; return b.maybe })
            run("list", () => { b.list = [2, 1]; b.list = [3]; return b.list.length })
            run("table", () => { b.table = { a: 2 }; b.table = { a: 9 }; return b.table.a })
            run("field", () => { b.info.kind = 2; b.info.kind = 9; return b.info.kind })
            run("fields", () => { b.info.kinds = [1, 2]; b.info.kinds = [5]; return b.info.kinds.length })
            run("copy", () => { var i = b.info; i.kind = 7; b.read(i) })

            // Enums of Qt are open, so any number the type can hold passes.
            run("align", () => b.align(Qt.AlignRight | Qt.AlignTop))
            run("align 1.5", () => b.align(1.5))
            run("align 1e20", () => b.align(1e20))
            run("flag", () => b.flag(Qt.AlignRight | Qt.AlignTop))
            run("flag 1.5", () => b.flag(1.5))
            run("way", () => b.way(Qt.Vertical))
            run("way 99", () => b.way(99))
            run("way 1.5", () => b.way(1.5))

            run("real 1.5", () => b.real(1.5))
            run("real 1e300", () => b.real(1e300))
            run("real -1e300", () => b.real(-1e300))
            run("real Infinity", () => b.real(Infinity))
            Qt.quit()
        }
    }
}
