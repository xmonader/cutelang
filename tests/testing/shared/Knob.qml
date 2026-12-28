import QtQuick
import Dials

Rectangle {
    width: 120
    height: 40
    Dial {
        id: dial
    }
    Text {
        objectName: "shown"
        text: dial.turns
    }
    MouseArea {
        objectName: "press"
        anchors.fill: parent
        onClicked: dial.turn()
    }
}
