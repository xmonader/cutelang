import QtQuick

// Writes down what its mouse area hears.
Rectangle {
    id: pad
    property string log: ""
    width: 100
    height: 80

    function note(what, mouse) {
        const shift = (mouse.modifiers & Qt.ShiftModifier) !== 0
        log += what + " " + Math.round(mouse.x) + "," + Math.round(mouse.y)
            + " shift=" + shift + " held=" + mouse.buttons + ";"
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onPressed: mouse => pad.note("press", mouse)
        onPositionChanged: mouse => pad.note("move", mouse)
        onReleased: mouse => pad.note("release", mouse)
    }
}
