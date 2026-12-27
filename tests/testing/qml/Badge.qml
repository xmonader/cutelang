import QtQuick

Rectangle {
    required property string label
    width: 120
    height: 40
    color: Shades.paper
    Text {
        objectName: "badgeText"
        anchors.centerIn: parent
        text: parent.label
    }
}
