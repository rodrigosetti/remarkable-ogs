import QtQuick

Item {
    id: panel
    property string player
    property int side
    property bool turn
    property bool uncertain
    property bool untimed
    property var clock
    property var score
    property int changes: 0
    height: 112; width: 1308
    Stone { side: panel.side; anchors.verticalCenter: parent.verticalCenter }
    Text {
        x: 96; width: panel.score ? panel.width - x - breakdown.width - 20 : panel.untimed ? panel.width - x : 490
        anchors.verticalCenter: parent.verticalCenter
        font.pixelSize: panel.score ? 39 : 48; font.bold: panel.turn
        fontSizeMode: Text.Fit; minimumPixelSize: 27
        elide: Text.ElideRight; textFormat: Text.PlainText
        text: panel.player
    }
    Loader {
        id: breakdown
        anchors.right: parent.right
        active: !!panel.score
        sourceComponent: ScoreLine { score: panel.score; side: panel.side }
    }
    Text {
        visible: !panel.untimed && !panel.score
        x: 600; anchors.verticalCenter: parent.verticalCenter
        font.pixelSize: 30; font.bold: panel.clock.overtime
        text: panel.clock.increment ? 'FISCHER\n+' + panel.clock.increment + ' s'
                                    : (panel.clock.overtime ? 'BYO-YOMI' : 'MAIN') + '\n' + panel.clock.periods + ' periods'
    }
    Text {
        visible: !panel.untimed && !panel.score
        anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
        font.family: Qt.platform.os === 'osx' ? 'Menlo' : 'monospace'
        font.pixelSize: 82; font.bold: true
        text: (panel.uncertain ? '? ' : '') + panel.clock.text
        onTextChanged: panel.changes++
    }
}
