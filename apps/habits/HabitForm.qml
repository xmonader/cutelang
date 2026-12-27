import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Habits

// The form for a new habit (row -1) or for an existing one. The model is
// asked to check and save; a reason it gives stays on the form.
Dialog {
    id: dialog
    objectName: "habitForm"
    property int row: -1
    property var weekdays: [false, false, false, false, false, false, false]

    modal: true
    anchors.centerIn: Overlay.overlay
    width: Math.min(380, (Overlay.overlay ? Overlay.overlay.width : 380) - 32)
    title: row < 0 ? qsTr("New habit") : qsTr("Edit habit")
    standardButtons: Dialog.NoButton

    function openFor(r) {
        row = r
        if (r < 0) {
            nameField.text = ""
            colourPick.value = Theme.swatches[0]
            kindBox.currentIndex = 0
            timesBox.value = 3
            weekdays = [true, true, true, true, true, false, false]
        } else {
            nameField.text = habits.valueOf(r, Roles.name)
            colourPick.value = habits.valueOf(r, Roles.colour)
            kindBox.currentIndex = habits.valueOf(r, Roles.scheduleKind)
            const value = habits.valueOf(r, Roles.scheduleValue)
            timesBox.value = kindBox.currentIndex === 2 ? value : 3
            weekdays = [0, 1, 2, 3, 4, 5, 6].map(i => kindBox.currentIndex === 1 && ((value >> i) & 1) === 1)
        }
        problem.text = ""
        open()
        nameField.forceActiveFocus()
    }

    function mask() {
        let m = 0
        for (let i = 0; i < 7; i++) {
            if (weekdays[i]) m += 1 << i
        }
        return m
    }

    function save() {
        const value = kindBox.currentIndex === 1 ? mask()
                    : kindBox.currentIndex === 2 ? timesBox.value : 0
        const msg = row < 0
            ? habits.addHabit(nameField.text, colourPick.value, kindBox.currentIndex, value)
            : habits.editHabit(row, nameField.text, colourPick.value, kindBox.currentIndex, value)
        if (msg === "") {
            close()
        } else {
            problem.text = msg
        }
    }

    contentItem: ColumnLayout {
        spacing: 10

        TextField {
            id: nameField
            objectName: "nameField"
            Layout.fillWidth: true
            placeholderText: qsTr("Name, for example Read ten pages")
            Keys.onReturnPressed: dialog.save()
            Keys.onEnterPressed: dialog.save()
            ToolTip.visible: hovered
            ToolTip.delay: 600
            ToolTip.text: qsTr("Up to 60 characters")
        }

        RowLayout {
            id: colourPick
            property string value: Theme.swatches[0]
            Layout.fillWidth: true
            spacing: 6
            Label { text: qsTr("Colour"); color: Theme.muted }
            Repeater {
                model: Theme.swatches
                Rectangle {
                    required property string modelData
                    width: 26
                    height: 26
                    radius: 13
                    color: modelData
                    border.width: colourPick.value === modelData ? 3 : 0
                    border.color: Theme.text
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("Colour %1").arg(modelData)
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: colourPick.value = modelData
                    }
                    ToolTip.visible: ma.containsMouse
                    ToolTip.delay: 600
                    ToolTip.text: modelData
                    MouseArea {
                        id: ma
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.NoButton
                    }
                }
            }
        }

        ComboBox {
            id: kindBox
            Layout.fillWidth: true
            model: [qsTr("Every day"), qsTr("Chosen weekdays"), qsTr("A number of times a week")]
        }

        RowLayout {
            visible: kindBox.currentIndex === 1
            Layout.fillWidth: true
            spacing: 2
            Repeater {
                model: [qsTr("Mon"), qsTr("Tue"), qsTr("Wed"), qsTr("Thu"), qsTr("Fri"), qsTr("Sat"), qsTr("Sun")]
                CheckBox {
                    required property string modelData
                    required property int index
                    text: modelData
                    checked: dialog.weekdays[index]
                    onToggled: {
                        const w = dialog.weekdays.slice()
                        w[index] = checked
                        dialog.weekdays = w
                    }
                }
            }
        }

        RowLayout {
            visible: kindBox.currentIndex === 2
            Layout.fillWidth: true
            Label { text: qsTr("Times a week"); color: Theme.muted }
            SpinBox {
                id: timesBox
                from: 1
                to: 7
                value: 3
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: qsTr("A week runs Monday to Sunday")
            }
        }

        Label {
            id: problem
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            color: Theme.danger
            text: ""
        }

        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button {
                text: qsTr("Cancel")
                onClicked: dialog.close()
            }
            Button {
                objectName: "saveHabit"
                text: qsTr("Save")
                highlighted: true
                onClicked: dialog.save()
            }
        }
    }
}
