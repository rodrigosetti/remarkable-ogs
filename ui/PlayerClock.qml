pragma Strict
pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: panel
    property string player
    property string rank
    property int side
    property bool turn
    property bool uncertain
    property bool hideClock
    property string system
    required property var clock
    property var score
    property int changes: 0
    height: 112; width: 1308
    PlayerState {
        id: display
        side: panel.side; clock: panel.clock; score: panel.score
    }
    Stone { side: panel.side; anchors.verticalCenter: parent.verticalCenter }
    PlayerLabel {
        x: 96
        width: display.scored ? panel.width - x - breakdown.width - 20 : panel.hideClock ? panel.width - x
              : (detail.text ? detail.x : digits.x) - x - 24
        anchors.verticalCenter: parent.verticalCenter
        font.pixelSize: display.scored ? 39 : 48; font.bold: panel.turn
        player: panel.player; rank: panel.rank
    }
    Item {
        id: breakdown
        anchors.right: parent.right
        width: childrenRect.width; height: panel.height
        Repeater {
            model: display.scored ? 1 : 0
            ScoreLine {
                side: panel.side; japanese: display.japanese; adjusted: display.adjusted
                territory: display.territory; added: display.added; subtotal: display.subtotal
                handicap: display.handicap; komi: display.komi; total: display.total
            }
        }
    }
    Text {
        id: detail
        objectName: 'clockDetail'
        visible: !panel.hideClock && !display.scored
        x: 600; width: 220; height: panel.height; verticalAlignment: Text.AlignVCenter
        font.pixelSize: 30; font.bold: display.overtime
        fontSizeMode: Text.Fit; minimumPixelSize: 22
        text: {
            switch (panel.system) {
            case 'byoyomi': return (display.overtime ? 'BYO-YOMI' : 'MAIN') + '\n' + display.periods + (display.periods === 1 ? ' period' : ' periods')
            case 'canadian': return (display.overtime ? 'CANADIAN' : 'MAIN') + '\n' + display.movesLeft + (display.movesLeft === 1 ? ' stone' : ' stones')
            case 'simple': return 'PER MOVE'
            case 'absolute': return 'ABSOLUTE'
            default: return ''
            }
        }
    }
    Text {
        id: digits
        objectName: 'clockDigits'
        visible: !panel.hideClock && !display.scored
        x: 840; width: panel.width - x; height: panel.height
        horizontalAlignment: Text.AlignRight; verticalAlignment: Text.AlignVCenter
        font.family: display.fontFamily
        font.pixelSize: 82; font.bold: true
        fontSizeMode: Text.Fit; minimumPixelSize: 36
        text: (panel.uncertain ? '? ' : '') + display.time
        onTextChanged: panel.changes++
    }
}
