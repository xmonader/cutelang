import QtQuick
import Counters

Rectangle {
    width: 120
    height: 40
    property Counter counter: Counter {}
    Text {
        objectName: "shown"
        text: parent.counter.count
    }
    MouseArea {
        objectName: "press"
        anchors.fill: parent
        onClicked: parent.counter.bump()
    }
}
