import QtQuick

Item {
    id: panel
    property string player
    property int side
    property bool turn
    property bool uncertain
    property var clock
    property int changes: 0
    height: 112; width: 1308
    Stone { side: panel.side; anchors.verticalCenter: parent.verticalCenter }
    Text {
        x: 96; width: 490; anchors.verticalCenter: parent.verticalCenter
        font.pixelSize: 48; font.bold: panel.turn
        elide: Text.ElideRight; textFormat: Text.PlainText
        text: panel.player
    }
    Text {
        x: 600; anchors.verticalCenter: parent.verticalCenter
        font.pixelSize: 30; font.bold: panel.clock.overtime
        text: panel.clock.increment ? 'FISCHER\n+' + panel.clock.increment + ' s'
                                    : (panel.clock.overtime ? 'BYO-YOMI' : 'MAIN') + '\n' + panel.clock.periods + ' periods'
    }
    Text {
        anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
        font.family: Qt.platform.os === 'osx' ? 'Menlo' : 'monospace'
        font.pixelSize: 82; font.bold: true
        text: (panel.uncertain ? '? ' : '') + panel.clock.text
        onTextChanged: panel.changes++
    }
}
