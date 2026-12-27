import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Habits

// A month of one habit. Past and today's days can be ticked; later days cannot.
Dialog {
    id: cal
    property int row: -1
    property string habitName: ""
    property date shown: new Date()
    property int revision: 0
    property string feedback: ""

    modal: true
    anchors.centerIn: Overlay.overlay
    width: Math.min(360, (Overlay.overlay ? Overlay.overlay.width : 360) - 32)
    title: habitName
    objectName: "calendar"
    standardButtons: Dialog.Close

    function openFor(r, name) {
        row = r
        habitName = name
        const t = new Date(habits.today + "T00:00:00")
        shown = new Date(t.getFullYear(), t.getMonth(), 1)
        feedback = ""
        open()
    }

    function shiftMonth(delta) {
        shown = new Date(shown.getFullYear(), shown.getMonth() + delta, 1)
    }

    // Monday-first offset of the first day, and the number of days in the month.
    function leadingBlanks() {
        return (new Date(shown.getFullYear(), shown.getMonth(), 1).getDay() + 6) % 7
    }

    function daysInMonth() {
        return new Date(shown.getFullYear(), shown.getMonth() + 1, 0).getDate()
    }

    function isoOf(day) {
        return Qt.formatDate(new Date(shown.getFullYear(), shown.getMonth(), day), "yyyy-MM-dd")
    }

    function tick(day) {
        const iso = isoOf(day)
        const msg = habits.toggleDay(row, iso)
        feedback = msg
        revision += 1
    }

    contentItem: ColumnLayout {
        spacing: 8

        RowLayout {
            Layout.fillWidth: true
            ToolButton {
                text: "<"
                onClicked: cal.shiftMonth(-1)
                Accessible.name: qsTr("Previous month")
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("Previous month")
            }
            Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: Qt.formatDate(cal.shown, "MMMM yyyy")
                font.bold: true
                color: Theme.text
            }
            ToolButton {
                text: ">"
                enabled: cal.shown < new Date(Number(habits.today.slice(0, 4)), Number(habits.today.slice(5, 7)) - 1, 1)
                onClicked: cal.shiftMonth(1)
                Accessible.name: qsTr("Next month")
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("Next month")
            }
        }

        GridLayout {
            Layout.alignment: Qt.AlignHCenter
            columns: 7
            columnSpacing: 4
            rowSpacing: 4

            Repeater {
                model: [qsTr("Mon"), qsTr("Tue"), qsTr("Wed"), qsTr("Thu"), qsTr("Fri"), qsTr("Sat"), qsTr("Sun")]
                Label {
                    required property string modelData
                    Layout.preferredWidth: 38
                    horizontalAlignment: Text.AlignHCenter
                    text: modelData
                    color: Theme.muted
                    font.pixelSize: 12
                }
            }

            Repeater {
                model: 42
                Rectangle {
                    id: cell
                    objectName: inMonth ? "day" + iso : ""
                    required property int index
                    readonly property int day: index - cal.leadingBlanks() + 1
                    readonly property bool inMonth: day >= 1 && day <= cal.daysInMonth()
                    readonly property string iso: inMonth ? cal.isoOf(day) : ""
                    readonly property bool future: inMonth && iso > habits.today
                    readonly property bool isToday: inMonth && iso === habits.today
                    readonly property bool done: cal.revision >= 0 && inMonth && habits.isDoneOn(cal.row, iso)

                    Layout.preferredWidth: 38
                    Layout.preferredHeight: 34
                    radius: 6
                    visible: inMonth
                    color: done ? Theme.done : Theme.track
                    border.width: isToday ? 2 : 0
                    border.color: Theme.accent
                    opacity: future ? 0.4 : 1

                    Label {
                        anchors.centerIn: parent
                        text: cell.day
                        color: cell.done ? "#ffffff" : Theme.text
                    }
                    MouseArea {
                        anchors.fill: parent
                        enabled: !cell.future
                        cursorShape: Qt.PointingHandCursor
                        onClicked: cal.tick(cell.day)
                    }
                    ToolTip.visible: cellHover.containsMouse
                    ToolTip.delay: 600
                    ToolTip.text: cell.future ? qsTr("This day has not come yet")
                                              : (cell.done ? qsTr("Done, click to untick") : qsTr("Click to tick"))
                    MouseArea {
                        id: cellHover
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.NoButton
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            color: cal.feedback !== "" ? Theme.danger : Theme.muted
            text: cal.feedback !== "" ? cal.feedback : qsTr("Click a day to tick it. Later days cannot be ticked.")
        }
    }
}
