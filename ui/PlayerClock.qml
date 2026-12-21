import QtQuick

Item {
    id: panel
    property string player
    property int side
    property bool turn
    property bool uncertain
    property bool hideClock
    property string system
    property string increment
    property var clock
    property var score
    property int changes: 0
    height: 112; width: 1308
    Stone { side: panel.side; anchors.verticalCenter: parent.verticalCenter }
    Text {
        x: 96; width: panel.score ? panel.width - x - breakdown.width - 20 : panel.hideClock ? panel.width - x : 480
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
        objectName: 'clockDetail'
        visible: !panel.hideClock && !panel.score
        x: 600; width: 220; height: panel.height; verticalAlignment: Text.AlignVCenter
        font.pixelSize: 30; font.bold: panel.clock.overtime
        fontSizeMode: Text.Fit; minimumPixelSize: 22
        text: {
            const c = panel.clock
            switch (panel.system) {
            case 'fischer': return 'FISCHER\n+' + panel.increment
            case 'byoyomi': return (c.overtime ? 'BYO-YOMI' : 'MAIN') + '\n' + c.periods + (c.periods === 1 ? ' period' : ' periods')
            case 'canadian': return (c.overtime ? 'CANADIAN' : 'MAIN') + '\n' + c.moves_left + (c.moves_left === 1 ? ' stone' : ' stones')
            case 'simple': return 'PER MOVE'
            case 'absolute': return 'ABSOLUTE'
            default: return ''
            }
        }
    }
    Text {
        objectName: 'clockDigits'
        visible: !panel.hideClock && !panel.score
        x: 840; width: panel.width - x; height: panel.height
        horizontalAlignment: Text.AlignRight; verticalAlignment: Text.AlignVCenter
        font.family: Qt.platform.os === 'osx' ? 'Menlo' : 'monospace'
        font.pixelSize: 82; font.bold: true
        fontSizeMode: Text.Fit; minimumPixelSize: 36
        text: (panel.uncertain ? '? ' : '') + panel.clock.text
        onTextChanged: panel.changes++
    }
}
