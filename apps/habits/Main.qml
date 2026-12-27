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
                onTriggered: Theme.dark = !Theme.dark
            }
        }
    }

    // One rectangle holds the tabs, the pages and the status line, so that the
    // whole window is painted in the theme colour.
    Rectangle {
        id: body
        anchors.fill: parent
        color: Theme.background

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            TabBar {
                id: tabs
                Layout.fillWidth: true
                TabButton { text: qsTr("Habits") }
                TabButton { text: qsTr("Focus") }
                TabButton { text: qsTr("Statistics") }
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
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        color: habits.lastError !== "" ? Theme.danger : Theme.text
                        text: habits.lastError
                    }
                    Button {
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
        if (habits.focusRunning || habits.lastError !== "") {
            close.accepted = false
            quitDialog.open()
        }
    }

    Dialog {
        id: quitDialog
        modal: true
        anchors.centerIn: Overlay.overlay
        title: qsTr("Quit Habits?")
        standardButtons: Dialog.Yes | Dialog.No
        Label {
            width: 300
            wrapMode: Text.WordWrap
            text: habits.focusRunning
                  ? qsTr("A focus session is running. Quitting loses it.")
                  : qsTr("The last save failed. Changes since then are only in this window.")
        }
        onAccepted: Qt.quit()
    }
}
