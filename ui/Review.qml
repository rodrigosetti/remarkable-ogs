pragma ComponentBehavior: Bound
import QtQuick

// The shared Board occupies y=234…1638. Only review navigation surrounds it.
Item {
    id: review
    required property var session
    signal action(var intent)
    readonly property var position: session.review
    readonly property bool canGoBack: session.moveNo > 0
    readonly property bool canGoForward: session.moveNo < position.total

    Rectangle {
        width: parent.width; height: 112; color: 'black'
        Text {
            x: 48; width: 892; height: parent.height; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 44; font.bold: true; color: 'white'; elide: Text.ElideRight
            text: 'REVIEW   /   ' + review.session.size + '×' + review.session.size + '   /   ' + review.session.result
        }
        Action {
            objectName: 'reviewBack'; x: 984; y: 6; width: 414; label: 'Back to library'
            onClicked: review.action({action:'backtolibrary'})
        }
    }
    SavedPlayers { x: 48; y: 138; width: 1308; game: review.session }
    Item {
        x: 48; y: 1638; width: 1308; height: 108
        Text {
            anchors.verticalCenter: parent.verticalCenter; font.pixelSize: 40; font.bold: true
            text: 'Move ' + review.session.moveNo + ' / ' + review.position.total
        }
        Text {
            anchors.centerIn: parent; font.pixelSize: 40
            text: review.session.turn === 1 ? 'Black to play' : 'White to play'
        }
        Text {
            anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; font.pixelSize: 40
            text: !review.position.vertex ? 'Start position' : 'Last: ' +
                  (review.position.lastBlack ? 'Black ' : 'White ') + review.position.vertex
        }
    }
    component Step: Action {
        required property string step
        objectName: 'review-' + step; width: 208
        onClicked: review.action({action:'navigate', step:step})
    }
    Row {
        x: 48; y: 1752; spacing: 12
        Step { label: 'First'; step: 'first'; enabled: review.canGoBack }
        Step { label: '−10'; step: 'backten'; enabled: review.canGoBack }
        Step { label: 'Previous'; step: 'previous'; enabled: review.canGoBack; primary: true }
        Step { label: 'Next'; step: 'next'; enabled: review.canGoForward; primary: true }
        Step { label: '+10'; step: 'forwardten'; enabled: review.canGoForward }
        Step { label: 'Last'; step: 'last'; enabled: review.canGoForward }
    }
}
