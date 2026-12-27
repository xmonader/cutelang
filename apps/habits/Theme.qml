pragma Singleton
import QtQuick

// The colours of the light and the dark theme. Main.qml sets `dark`.
QtObject {
    property bool dark: false

    readonly property color background: dark ? "#1b1d22" : "#f4f5f7"
    readonly property color surface: dark ? "#2a2e36" : "#ffffff"
    readonly property color text: dark ? "#e8eaed" : "#1d2026"
    readonly property color muted: dark ? "#a3a9b3" : "#5f6670"
    readonly property color accent: dark ? "#8ab4f8" : "#2f5fb3"
    readonly property color danger: dark ? "#ff8a80" : "#b3261e"
    readonly property color track: dark ? "#3c424c" : "#dfe2e8"
    readonly property color done: dark ? "#7fcf8f" : "#2e7d3a"

    // The colours a habit can have. The model stores the hex text.
    readonly property var swatches: ["#3366cc", "#cc3333", "#33aa55", "#e69500",
                                     "#8e44ad", "#17a2b8", "#d63384", "#6c757d"]
}
