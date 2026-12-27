import QtQuick
import Demo
Window {
    visible: false
    Backend { id: b
        onBoth: (items, one) => b.say("qml both " + items.length + " " + one.label)
        onTwo: (items, kind, n) => b.say("qml two " + items.length + " " + kind + " " + n)
    }
    function t(n, f) { try { b.say(n + " " + f()) } catch (e) { b.say(n + " ERR " + e.message) } }
    Timer { interval: 0; running: true; onTriggered: {
        t("list", () => b.list().length + b.list()[0].label)
        t("count", () => b.count(b.list()))
        t("table", () => b.table().a.label)
        t("sum", () => b.sum({x: b.item()}))
        t("fire", () => b.fire())
        t("emit", () => b.two([b.item()], 1, 4))
        t("bad", () => b.two([b.item()], 9, 4))
        t("both", () => b.both(b.list(), b.item()))
        Qt.quit()
    } }
}
