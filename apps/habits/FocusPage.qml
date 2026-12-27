import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Habits

// The focus timer. The clock comes from the model; this page only asks it,
// on a short timer, for the time left.
Item {
    id: page

    readonly property bool paused: !habits.focusRunning && habits.focusPhase !== "Ready"
                                   && habits.focusPhase !== "Done"

    function toggle() {
        if (habits.focusRunning) {
            habits.pauseTimer()
        } else {
            focusMsg.text = habits.startTimer(habitBox.currentIndex, workBox.value, breakBox.value)
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        spacing: 12

        Label {
            Layout.alignment: Qt.AlignHCenter
            objectName: "focusPhase"
            text: habits.focusPhase + (page.paused ? qsTr(" (paused)") : "")
            font.pixelSize: 18
            color: Theme.muted
        }

        Label {
            Layout.alignment: Qt.AlignHCenter
            objectName: "timeLeft"
            text: habits.focusPhase === "Ready" ? workBox.value + ":00" : habits.focusLeft
            font.pixelSize: 72
            font.bold: true
            color: Theme.text
            Accessible.name: qsTr("Time left")
        }

        GridLayout {
            Layout.fillWidth: true
            columns: 2
            columnSpacing: 12
            rowSpacing: 8

            Label { text: qsTr("Habit"); color: Theme.muted }
            ComboBox {
                id: habitBox
                Layout.fillWidth: true
                model: habits
                textRole: "name"
                enabled: !habits.focusRunning && !page.paused
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("The finished work phases count for this habit")
            }
            Label { text: qsTr("Work minutes"); color: Theme.muted }
            SpinBox {
                id: workBox
                from: 1
                to: 180
                value: 25
                enabled: !habits.focusRunning && !page.paused
            }
            Label { text: qsTr("Break minutes"); color: Theme.muted }
            SpinBox {
                id: breakBox
                from: 1
                to: 60
                value: 5
                enabled: !habits.focusRunning && !page.paused
            }
        }

        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: 12
            Button {
                objectName: "startTimer"
                text: habits.focusRunning ? qsTr("Pause") : (page.paused ? qsTr("Resume") : qsTr("Start"))
                highlighted: true
                focus: true
                onClicked: page.toggle()
                Keys.onSpacePressed: page.toggle()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("Start, pause or resume (Space)")
            }
            Button {
                text: qsTr("Reset")
                enabled: habits.focusPhase !== "Ready"
                onClicked: {
                    habits.resetTimer()
                    focusMsg.text = ""
                }
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("Stop and forget the session, counting nothing")
            }
        }

        Label {
            id: focusMsg
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            color: Theme.danger
            text: ""
        }

        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            color: Theme.muted
            text: habitBox.count === 0
                  ? qsTr("Add a habit first. A session counts for one habit.")
                  : qsTr("Each finished work phase adds one session to its habit. The time is read from the clock, so a late tick or a sleeping computer does not lose time.")
        }

        Item { Layout.fillHeight: true }
    }

    Timer {
        interval: 250
        repeat: true
        running: habits.focusRunning
        onTriggered: habits.tickTimer()
    }
}
