import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Habits

ApplicationWindow {
    id: win
    visible: true
    width: 480
    height: 680
    minimumWidth: 380
    minimumHeight: 520
    title: "Habits"
    color: Theme.background

    palette.window: Theme.background
    palette.windowText: Theme.text
    palette.base: Theme.surface
    palette.text: Theme.text
    palette.button: Theme.surface
    palette.buttonText: Theme.text
    palette.highlight: Theme.accent
    palette.highlightedText: "#ffffff"
    palette.placeholderText: Theme.muted
    palette.toolTipBase: Theme.surface
    palette.toolTipText: Theme.text

    menuBar: MenuBar {
        Menu {
            title: qsTr("&File")
            Action {
                text: qsTr("&New habit")
                shortcut: "Ctrl+N"
                onTriggered: {
                    tabs.currentIndex = 0
                    habitsPage.openForm(-1)
                }
            }
            MenuSeparator {}
            Action {
                text: qsTr("&Quit")
                shortcut: "Ctrl+Q"
                onTriggered: win.close()
            }
        }
        Menu {
            title: qsTr("&Edit")
            Action {
                text: qsTr("&Undo")
                shortcut: "Ctrl+Z"
                enabled: habits.undoLabel !== ""
                onTriggered: habits.undo()
            }
        }
        Menu {
            title: qsTr("&View")
            Action {
                text: Theme.dark ? qsTr("Use the &light theme") : qsTr("Use the &dark theme")
                shortcut: "Ctrl+T"
                onTriggered: habits.chooseTheme(!habits.dark)
            }
        }
    }

    // The model keeps the choice, so that it is there at the next start.
    Binding {
        target: Theme
        property: "dark"
        value: habits.dark
    }

    // "Done today" and the streaks follow the calendar while the window is open.
    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: habits.checkDate()
    }
    onActiveChanged: if (active) habits.checkDate()

    // One rectangle holds the tabs, the pages and the status line, so that the
    // whole window is painted in the theme colour.
    Rectangle {
        id: body
        objectName: "body"
        anchors.fill: parent
        color: Theme.background

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            TabBar {
                id: tabs
                Layout.fillWidth: true
                TabButton { objectName: "habitsTab"; text: qsTr("Habits") }
                TabButton { objectName: "focusTab"; text: qsTr("Focus") }
                TabButton { objectName: "statsTab"; text: qsTr("Statistics") }
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: tabs.currentIndex

                HabitsPage {
                    id: habitsPage
                }
                FocusPage {}
                StatsPage {}
            }

            // Says what went wrong last, and offers the undo of the last change.
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: bar.implicitHeight + 16
                visible: habits.lastError !== "" || habits.undoLabel !== ""
                color: Theme.surface

                RowLayout {
                    id: bar
                    anchors.fill: parent
                    anchors.margins: 8
                    Label {
                        objectName: "errorLabel"
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        color: habits.lastError !== "" ? Theme.danger : Theme.text
                        text: habits.lastError
                    }
                    Button {
                        objectName: "undoButton"
                        visible: habits.lastError === "" && habits.undoLabel !== ""
                        text: habits.undoLabel
                        onClicked: habits.undo()
                        ToolTip.visible: hovered
                        ToolTip.text: qsTr("Undo the last change (Ctrl+Z)")
                    }
                }
            }
        }
    }

    // Closing with a focus session running, or with a save that failed, asks first.
    onClosing: function (close) {
        if (habits.focusRunning || habits.unsaved) {
            close.accepted = false
            quitDialog.open()
        }
    }

    Dialog {
        id: quitDialog
        objectName: "quitDialog"
        modal: true
        anchors.centerIn: Overlay.overlay
        title: qsTr("Quit Habits?")
        // With a footer of its own, a width taken from the contents would
        // depend on itself.
        width: 340
        footer: DialogButtonBox {
            Button {
                objectName: "quitNo"
                text: qsTr("No")
                DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
            }
            Button {
                objectName: "quitYes"
                text: qsTr("Yes")
                DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
            }
        }
        Label {
            width: parent.width
            wrapMode: Text.WordWrap
            text: habits.focusRunning
                  ? qsTr("A focus session is running. Quitting loses it.")
                  : qsTr("The last save failed. Changes since then are only in this window.")
        }
        onAccepted: Qt.quit()
    }
}
