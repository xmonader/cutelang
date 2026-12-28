import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import QtQuick.Controls.Basic

Window {
    id: root
    objectName: "dashboardWindow"
    title: dashboard.projectName + " - Dashboard"
    width: 860
    height: 640
    minimumWidth: 640
    minimumHeight: 480
    visible: true
    color: "#ffffff"

    component Heading: Text {
        font.pixelSize: 15
        font.bold: true
        color: "#1c1f23"
    }

    component Tile: Rectangle {
        property string caption
        property int value
        property string name
        Layout.fillWidth: true
        implicitHeight: 72
        radius: 6
        color: "#f2f4f7"
        Column {
            anchors.centerIn: parent
            Text {
                objectName: name
                anchors.horizontalCenter: parent.horizontalCenter
                text: value
                font.pixelSize: 26
                color: "#1c1f23"
            }
            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: caption
                color: "#4d535b"
            }
        }
    }

    component Bars: Column {
        id: bars
        property var rows: []
        property string prefix
        property int largest: {
            var m = 1
            for (var i = 0; i < rows.length; i++)
                m = Math.max(m, rows[i].value)
            return m
        }
        spacing: 4
        Repeater {
            model: bars.rows
            RowLayout {
                required property var modelData
                required property int index
                width: bars.width
                Text {
                    Layout.preferredWidth: 90
                    elide: Text.ElideRight
                    text: modelData.label
                    color: "#1c1f23"
                }
                Item {
                    Layout.fillWidth: true
                    implicitHeight: 14
                    Rectangle {
                        width: parent.width * modelData.value / bars.largest
                        height: parent.height
                        radius: 3
                        color: "#3d6fb4"
                    }
                }
                Text {
                    objectName: bars.prefix + index
                    Layout.preferredWidth: 24
                    horizontalAlignment: Text.AlignRight
                    text: modelData.value
                    color: "#1c1f23"
                }
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Tile { caption: "Tasks"; name: "total"; value: dashboard.total }
            Tile { caption: "Open"; name: "open"; value: dashboard.open }
            Tile { caption: "Done"; name: "done"; value: dashboard.done }
            Tile { caption: "Blocked"; name: "blocked"; value: dashboard.blocked }
            Tile { caption: "Open hours"; name: "openHours"; value: dashboard.openHours }
        }

        Heading { text: "Open tasks over the last " + dashboard.burndown.length + " days" }

        Item {
            id: chart
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.minimumHeight: 120
            Text {
                anchors.left: parent.left
                anchors.top: parent.top
                text: dashboard.peak
                color: "#4d535b"
                font.pixelSize: 11
            }
            Row {
                id: days
                anchors.fill: parent
                anchors.leftMargin: 28
                anchors.bottomMargin: 16
                spacing: 2
                Repeater {
                    model: dashboard.burndown
                    Item {
                        required property var modelData
                        required property int index
                        width: (days.width - 2 * (dashboard.burndown.length - 1)) / Math.max(1, dashboard.burndown.length)
                        height: days.height
                        Rectangle {
                            objectName: "day" + index
                            anchors.bottom: parent.bottom
                            width: parent.width
                            height: parent.height * modelData.openTasks / dashboard.peak
                            color: "#3d6fb4"
                        }
                        HoverHandler { id: hover }
                        ToolTip.visible: hover.hovered
                        ToolTip.text: modelData.date + ": " + modelData.openTasks + " open, " + modelData.openHours + " h"
                    }
                }
            }
            Text {
                anchors.left: days.left
                anchors.bottom: parent.bottom
                text: dashboard.burndown.length ? dashboard.burndown[0].date : ""
                color: "#4d535b"
                font.pixelSize: 11
            }
            Text {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                text: dashboard.burndown.length ? dashboard.burndown[dashboard.burndown.length - 1].date : ""
                color: "#4d535b"
                font.pixelSize: 11
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 200
            spacing: 24

            ColumnLayout {
                Layout.preferredWidth: 250
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                Heading { text: "By state" }
                Bars { Layout.fillWidth: true; prefix: "state"; rows: dashboard.states }
            }
            ColumnLayout {
                Layout.preferredWidth: 250
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                Heading { text: "Open tasks by label" }
                Text { visible: dashboard.labels.length === 0; text: "No tasks yet"; color: "#4d535b" }
                Bars { Layout.fillWidth: true; prefix: "label"; rows: dashboard.labels }
            }
            ColumnLayout {
                Layout.preferredWidth: 280
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.alignment: Qt.AlignTop
                Heading { objectName: "overdueHeading"; text: "Overdue (" + dashboard.overdue.length + ")" }
                Text { visible: dashboard.overdue.length === 0; text: "Nothing is overdue"; color: "#4d535b" }
                ListView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: dashboard.overdue
                    delegate: Text {
                        required property var modelData
                        required property int index
                        objectName: "overdue" + index
                        width: ListView.view.width
                        elide: Text.ElideRight
                        text: modelData.title + " (" + modelData.days + (modelData.days === 1 ? " day)" : " days)")
                        color: "#b3261e"
                    }
                }
            }
        }
    }
}
