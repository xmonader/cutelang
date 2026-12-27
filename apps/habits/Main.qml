import QtQuick
import QtQuick.Controls
import Habits

ApplicationWindow {
    id: win
    visible: true
    width: 480
    height: 640
    title: "Habits"

    HabitModel {
        id: habits
        Component.onCompleted: habits.add("Read", "#3366cc")
    }

    ListView {
        anchors.fill: parent
        model: habits
        delegate: ItemDelegate {
            width: ListView.view.width
            text: model.name
        }
    }
}
