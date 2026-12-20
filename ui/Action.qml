import QtQuick

Rectangle {
    id: button
    property string label
    property bool primary: false
    signal clicked()
    width: 304; height: 100
    readonly property bool filled: (primary && enabled) !== touch.pressed
    color: filled ? 'black' : 'white'
    border.width: enabled ? 4 : 1
    Text {
        anchors.centerIn: parent
        text: button.label
        font.pixelSize: 38; font.bold: button.enabled
        color: button.filled ? 'white' : 'black'
    }
    MouseArea { id: touch; anchors.fill: parent; onClicked: button.clicked() }
}
