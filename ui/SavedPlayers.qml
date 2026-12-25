pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: players
    required property var game
    height: 72

    component Player: Item {
        id: seat
        required property int side
        width: players.width / 2 - 16; height: players.height
        Stone { side: seat.side; width: 48; anchors.verticalCenter: parent.verticalCenter }
        PlayerLabel {
            x: 68; width: parent.width - x; height: parent.height
            verticalAlignment: Text.AlignVCenter; font.pixelSize: 44; font.bold: true
            player: seat.side === 1 ? players.game.black : players.game.white
            rank: (seat.side === 1 ? players.game.blackRank : players.game.whiteRank) || ''
        }
    }
    Player { side: 1 }
    Player { side: 2; anchors.right: parent.right }
}
