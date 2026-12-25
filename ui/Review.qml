pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: review
    required property var session
    required property Board grid
    signal action(var intent)
    readonly property var position: session.review
    readonly property bool canGoBack: session.moveNo > 0
    readonly property bool canGoForward: session.moveNo < position.total
    readonly property bool trying: position.trialCount > 0
    readonly property var choices: position.choices || []
    readonly property int passIndex: choices.findIndex(choice => choice.point === null)
    readonly property bool confirming: !!position.confirmingExit

    function letter(index: int): string {
        let label = ''
        while (index >= 0) {
            label = String.fromCharCode(65 + index % 26) + label
            index = Math.floor(index / 26) - 1
        }
        return label
    }

    // Visual only: the board handles press, drag, cancellation and release.
    Repeater {
        model: review.choices
        Rectangle {
            id: marker
            required property int index
            required property var modelData
            readonly property int point: modelData.point ?? -1
            visible: point >= 0
            width: Math.round(review.grid.pitch * 0.72); height: width
            x: review.grid.x + review.grid.intersection(point % review.grid.size) - width / 2
            y: review.grid.y + review.grid.intersection(Math.floor(point / review.grid.size)) - height / 2
            color: modelData.selected ? 'black' : 'white'
            border.width: 4; radius: 6
            Text {
                objectName: 'reviewMarker' + marker.point
                anchors.fill: parent; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                font.pixelSize: Math.round(marker.width * 0.72); font.bold: true
                fontSizeMode: Text.HorizontalFit; minimumPixelSize: 18
                color: marker.modelData.selected ? 'white' : 'black'
                text: review.letter(marker.index)
            }
        }
    }

    Rectangle {
        width: parent.width; height: 112; color: 'black'
        Text {
            x: 48; width: 620; height: parent.height; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 44; font.bold: true; color: 'white'; elide: Text.ElideRight
            fontSizeMode: Text.HorizontalFit; minimumPixelSize: 30
            text: review.trying ? 'UNSAVED VARIATION   /   +' + review.position.trialCount
                  : (review.position.variation ? 'VARIATION' : 'REVIEW') + '   /   ' +
                    review.session.size + '×' + review.session.size + '   /   ' + review.session.result
        }
        Text {
            x: 680; width: 288; height: parent.height; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 36; font.bold: true; color: 'white'
            visible: review.choices.length > 0
            text: review.choices[0]?.actual ? 'A: Actual game' : 'Variations'
        }
        Action {
            objectName: 'reviewBack'; x: 984; y: 6; width: 414; label: 'Back to library'
            onClicked: review.action({action:'backtolibrary'})
        }
    }
    SavedPlayers {
        x: 48; y: 138; width: (mainLine.visible ? mainLine.x : 1356) - x - 16
        visible: !review.trying && !review.session.note; game: review.session
    }
    Action {
        id: mainLine
        x: 930; y: 123; width: 426
        visible: !review.trying && !!review.position.variation
        label: 'Return to main line'; onClicked: review.action({action:'mainline'})
    }
    Text {
        x: 48; y: 112; width: (mainLine.visible ? mainLine.x : 1356) - x - 16; height: 122
        verticalAlignment: Text.AlignVCenter; fontSizeMode: Text.HorizontalFit; minimumPixelSize: 24
        visible: review.trying || !!review.session.note; font.pixelSize: 38; font.bold: !!review.session.note
        textFormat: Text.PlainText
        text: review.session.note || 'Play on, step back, or save this line. The actual game stays unchanged.'
    }
    Item {
        x: 48; y: 1638; width: 1040; height: 108
        Text {
            anchors.verticalCenter: parent.verticalCenter; font.pixelSize: 40; font.bold: true
            text: 'Move ' + review.session.moveNo + (review.trying ? '' : ' / ' + review.position.total)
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
    Action {
        objectName: 'reviewPass'; x: 1112; y: 1642; width: 244
        enabled: !review.confirming
        label: review.passIndex < 0 ? 'Pass' : review.letter(review.passIndex) + ': Pass'
        primary: review.passIndex >= 0 && review.choices[review.passIndex].selected
        onClicked: review.action({action:'trialpass'})
    }
    component Step: Action {
        required property string step
        objectName: 'review-' + step; width: 208
        onClicked: review.action({action:'navigate', step:step})
    }
    Row {
        x: 48; y: 1752; spacing: 12; visible: !review.trying
        Step { label: 'First'; step: 'first'; enabled: review.canGoBack }
        Step { label: '−10'; step: 'backten'; enabled: review.canGoBack }
        Step { label: 'Previous'; step: 'previous'; enabled: review.canGoBack; primary: true }
        Step { label: 'Next'; step: 'next'; enabled: review.canGoForward; primary: true }
        Step { label: '+10'; step: 'forwardten'; enabled: review.canGoForward }
        Step { label: 'Last'; step: 'last'; enabled: review.canGoForward }
    }
    Row {
        x: 48; y: 1752; spacing: 16; visible: review.trying
        enabled: !review.confirming
        Action { width: 380; label: 'Step back'; onClicked: review.action({action:'trialback'}) }
        Action { width: 352; label: 'Discard'; onClicked: review.action({action:'discardtrial'}) }
        Action {
            width: 544; label: 'Save variation'; primary: true
            onClicked: review.action({action:'savevariation'})
        }
    }
    Rectangle {
        anchors.fill: parent; color: '#99000000'; visible: review.confirming
        MouseArea { anchors.fill: parent }
        Rectangle {
            anchors.centerIn: parent; width: 1024; height: dialog.height + 112; border.width: 5
            Column {
                id: dialog
                x: 60; y: 56; width: 904; spacing: 24
                Text {
                    font.pixelSize: 54; font.bold: true
                    text: 'Discard unsaved moves?'
                }
                Text { font.pixelSize: 38; text: 'Your saved game will not change.' }
                Row {
                    spacing: 24
                    Action { width: 440; label: 'Keep trying'; onClicked: review.action({action:'keeptrying'}) }
                    Action {
                        width: 440; label: 'Discard and exit'
                        onClicked: review.action({action:'discardandexit'})
                    }
                }
            }
        }
    }
}
