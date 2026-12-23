pragma Strict
import QtQuick

Rectangle {
    id: row
    required property string label
    required property string description
    property bool checked: false
    signal toggled(bool checked)

    Accessible.role: Accessible.CheckBox
    Accessible.name: label
    Accessible.description: description
    Accessible.checked: checked
    Accessible.onPressAction: if (enabled) toggled(!checked)

    implicitHeight: Math.max(120, copy.implicitHeight + 48)
    color: 'white'
    border.width: row.enabled ? 4 : 1

    Column {
        id: copy
        anchors.left: parent.left; anchors.leftMargin: 24
        anchors.right: indicator.left; anchors.rightMargin: 24
        anchors.verticalCenter: parent.verticalCenter
        spacing: 6
        Text {
            width: parent.width; text: row.label; textFormat: Text.PlainText; wrapMode: Text.Wrap
            font.pixelSize: 40; font.bold: true
        }
        Text {
            width: parent.width; text: row.description; textFormat: Text.PlainText; wrapMode: Text.Wrap
            font.pixelSize: 34
        }
    }
    Rectangle {
        id: indicator
        anchors.right: parent.right; anchors.rightMargin: 24
        anchors.verticalCenter: parent.verticalCenter
        width: 160; height: 72; border.width: 4
        color: row.checked ? 'black' : 'white'
        Text {
            anchors.centerIn: parent
            text: row.checked ? 'On' : 'Off'; color: row.checked ? 'white' : 'black'
            font.pixelSize: 38; font.bold: true
        }
    }
    MouseArea { anchors.fill: parent; onClicked: row.toggled(!row.checked) }
}
