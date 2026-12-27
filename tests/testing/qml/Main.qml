import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Panel

ApplicationWindow {
    width: 320
    height: 240
    visible: true

    Shortcut {
        sequence: "Ctrl+Q"
        onActivated: Qt.quit()
    }

    ColumnLayout {
        anchors.fill: parent

        Label {
            objectName: "count"
            text: model.count
        }
        Button {
            objectName: "add"
            text: "Add"
            onClicked: model.add()
        }
        Button {
            objectName: "later"
            text: "Later"
            onClicked: model.addLater()
        }
        TextField {
            objectName: "name"
            onTextEdited: model.name = text
        }
        Button {
            objectName: "broken"
            text: "Broken"
            onClicked: model.nothing()
        }
        Repeater {
            model: 3
            Label {
                required property int index
                objectName: "row" + index
                text: "row " + index
            }
        }
        Label {
            objectName: "hidden"
            visible: false
        }
    }
}
