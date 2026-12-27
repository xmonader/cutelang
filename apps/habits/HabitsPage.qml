import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Habits

// The list of habits. Each row ticks today, opens the calendar, edits,
// archives or deletes the habit. A delete can be undone from the footer.
Item {
    id: page

    function openForm(row) {
        form.openFor(row)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 12
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            Label {
                Layout.fillWidth: true
                text: qsTr("Habits")
                font.pixelSize: 22
                font.bold: true
                color: Theme.text
            }
            Button {
                objectName: "newHabit"
                text: qsTr("New habit")
                highlighted: true
                onClicked: page.openForm(-1)
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("Add a habit (Ctrl+N)")
            }
        }

        Label {
            visible: list.count === 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            wrapMode: Text.WordWrap
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: Theme.muted
            text: qsTr("No habits yet. Press Ctrl+N or New habit to add the first one.")
        }

        ListView {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 8
            visible: count > 0
            model: habits
            focus: true
            Keys.onSpacePressed: if (currentIndex >= 0) habits.toggleDay(currentIndex, habits.today)
            Keys.onReturnPressed: if (currentIndex >= 0) page.openForm(currentIndex)

            delegate: Rectangle {
                id: row
                required property int index
                required property string name
                required property string colour
                required property string scheduleText
                required property int currentStreak
                required property int longestStreak
                required property bool archived
                required property int focusSessions
                required property bool doneToday

                width: ListView.view.width
                height: 92
                radius: 8
                color: Theme.surface
                opacity: archived ? 0.55 : 1

                Rectangle {
                    width: 6
                    height: parent.height - 16
                    anchors.left: parent.left
                    anchors.leftMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    radius: 3
                    color: row.colour
                }

                MouseArea {
                    objectName: "openCalendar" + row.index
                    anchors.fill: parent
                    anchors.rightMargin: 230
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        list.currentIndex = row.index
                        calendar.openFor(row.index, row.name)
                    }
                    ToolTip.visible: containsMouse
                    ToolTip.delay: 600
                    ToolTip.text: qsTr("Open the calendar to tick past days")
                }

                ColumnLayout {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.leftMargin: 20
                    anchors.rightMargin: 230
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2

                    Label {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: row.name + (row.archived ? qsTr("  (archived)") : "")
                        font.bold: true
                        color: Theme.text
                    }
                    Label {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: row.scheduleText
                        color: Theme.muted
                    }
                    Label {
                        objectName: "summary" + row.index
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        color: Theme.muted
                        text: qsTr("Streak %1, best %2, %3")
                              .arg(row.currentStreak).arg(row.longestStreak)
                              .arg(habits.sessionsLabel(row.focusSessions))
                    }
                }

                ColumnLayout {
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    width: 200
                    spacing: 2

                    RowLayout {
                        Layout.fillWidth: true
                        CheckBox {
                            objectName: "done" + row.index
                            text: qsTr("Done today")
                            checked: row.doneToday
                            enabled: !row.archived
                            onClicked: habits.toggleDay(row.index, habits.today)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: qsTr("Tick or untick today (Space)")
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        ToolButton {
                            text: qsTr("Edit")
                            onClicked: page.openForm(row.index)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: qsTr("Change the name, colour or schedule (Enter)")
                        }
                        ToolButton {
                            text: row.archived ? qsTr("Restore") : qsTr("Archive")
                            onClicked: habits.setArchived(row.index, !row.archived)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: row.archived
                                          ? qsTr("Show this habit as active again")
                                          : qsTr("Keep the history, stop asking for it")
                        }
                        ToolButton {
                            text: qsTr("Delete")
                            onClicked: habits.deleteHabit(row.index)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: qsTr("Delete this habit and its history (Ctrl+Z undoes it)")
                        }
                    }
                }
            }
        }
    }

    HabitForm {
        id: form
    }

    HabitCalendar {
        id: calendar
    }
}
