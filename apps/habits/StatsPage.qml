import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Habits

// Completion per week for the last 12 weeks, drawn with rectangles, and a line
// per habit. The numbers come from the model and are read again when it changes.
Item {
    id: page
    property var rates: []

    function refresh() {
        rates = habits.weeklyCompletion(12)
    }

    // The Monday that begins the week `back` weeks before this one, as "d MMM".
    function weekLabel(back) {
        const d = new Date(habits.today + "T00:00:00")
        const monday = new Date(d.getFullYear(), d.getMonth(), d.getDate() - ((d.getDay() + 6) % 7) - 7 * back)
        return Qt.formatDate(monday, "d MMM")
    }

    Component.onCompleted: refresh()
    onVisibleChanged: if (visible) refresh()
    Connections {
        target: habits
        function onModelReset() { page.refresh() }
        function onDataChanged() { page.refresh() }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 12
        spacing: 10

        Label {
            text: qsTr("Completion per week")
            font.pixelSize: 22
            font.bold: true
            color: Theme.text
        }
        Label {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            color: Theme.muted
            text: qsTr("Each bar is the mean share of the goal met by the active habits in that week (Monday to Sunday). An empty week had no goal.")
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 230
            spacing: 4

            Repeater {
                model: page.rates
                ColumnLayout {
                    required property int index
                    required property int modelData
                    Layout.fillWidth: true
                    spacing: 2

                    Label {
                        Layout.alignment: Qt.AlignHCenter
                        font.pixelSize: 11
                        color: Theme.muted
                        text: modelData < 0 ? "" : modelData + "%"
                    }
                    Item {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 180
                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: parent.height
                            color: Theme.track
                            radius: 3
                            opacity: 0.5
                        }
                        Rectangle {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            height: modelData < 0 ? 0 : parent.height * modelData / 100
                            color: Theme.accent
                            radius: 3
                            Accessible.name: qsTr("Week %1: %2 percent").arg(page.weekLabel(11 - index)).arg(modelData)
                        }
                    }
                    Label {
                        Layout.alignment: Qt.AlignHCenter
                        font.pixelSize: 10
                        color: Theme.muted
                        text: page.weekLabel(11 - index)
                    }
                }
            }
        }

        Label {
            text: qsTr("Habits")
            font.pixelSize: 16
            font.bold: true
            color: Theme.text
        }
        ListView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 6
            model: habits
            delegate: Label {
                required property string name
                required property int currentStreak
                required property int longestStreak
                required property int focusSessions
                required property bool archived
                width: ListView.view.width
                elide: Text.ElideRight
                color: Theme.text
                text: name + (archived ? qsTr(" (archived)") : "") + qsTr(": streak %1, best %2, %3")
                      .arg(currentStreak).arg(longestStreak).arg(habits.sessionsLabel(focusSessions))
            }
        }
    }
}
