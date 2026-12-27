pragma Singleton
import QtQuick

// The role numbers of the habit list, as the controller defines them (Qt.UserRole + n).
QtObject {
    readonly property int name: 257
    readonly property int colour: 258
    readonly property int scheduleKind: 265
    readonly property int scheduleValue: 266
}
