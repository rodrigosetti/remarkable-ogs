pragma ComponentBehavior: Bound
import QtQuick

// The shared Board occupies y=234…1638. Only dialogs intercept its gestures.
Item {
    id: review
    required property var session
    signal action(var intent)
    readonly property var position: session.review
    readonly property bool canGoBack: session.moveNo > 0
    readonly property bool canGoForward: session.moveNo < position.total
    readonly property bool trying: !!position.trying
    readonly property bool dirty: position.trialCount > 0
    readonly property var choices: position.choices || []
    property int choicePage: -1
    readonly property int pageSize: 6
    readonly property bool choosing: choicePage >= 0
    readonly property bool confirming: !!position.confirmingExit

    Rectangle {
        width: parent.width; height: 112; color: 'black'
        Text {
            x: 48; width: 620; height: parent.height; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 44; font.bold: true; color: 'white'; elide: Text.ElideRight
            fontSizeMode: Text.HorizontalFit; minimumPixelSize: 30
            text: review.trying ? 'TRY MOVES   /   +' + review.position.trialCount
                  : (review.position.variation ? 'VARIATION' : 'REVIEW') + '   /   ' +
                    review.session.size + '×' + review.session.size + '   /   ' + review.session.result
        }
        Action {
            x: 684; y: 6; width: 288; visible: !review.trying
            label: 'Try moves'; onClicked: review.action({action:'trymoves'})
        }
        Action {
            objectName: 'reviewBack'; x: 984; y: 6; width: 414; label: 'Back to library'
            onClicked: review.action({action:'backtolibrary'})
        }
    }
    SavedPlayers {
        x: 48; y: 138; width: lineActions.x - x - 16
        visible: !review.trying; game: review.session
    }
    Row {
        id: lineActions
        anchors.right: parent.right; anchors.rightMargin: 48; y: 123; spacing: 12
        visible: !review.trying
        Action {
            width: 426; visible: !!review.position.variation
            label: 'Return to main line'; onClicked: review.action({action:'mainline'})
        }
        Action {
            objectName: 'reviewLines'; width: 272; visible: review.choices.length > 0
            label: 'Lines (' + review.choices.length + ')'; onClicked: review.choicePage = 0
        }
    }
    Text {
        x: 48; y: 112; width: 1308; height: 122; verticalAlignment: Text.AlignVCenter
        visible: review.trying; font.pixelSize: 38; font.bold: !!review.session.note
        textFormat: Text.PlainText
        text: review.session.note || 'Tap an empty point to try a move. The game stays unchanged.'
    }
    Item {
        x: 48; y: 1638; width: 1308; height: 108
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
        Action { width: 232; label: 'Pass'; onClicked: review.action({action:'trialpass'}) }
        Action {
            width: 300; label: 'Step back'; enabled: review.dirty
            onClicked: review.action({action:'trialback'})
        }
        Action { width: 268; label: 'Discard'; onClicked: review.action({action:'discardtrial'}) }
        Action {
            width: 460; label: 'Save variation'; primary: true; enabled: review.dirty
            onClicked: review.action({action:'savevariation'})
        }
    }
    Rectangle {
        anchors.fill: parent; color: '#99000000'; visible: review.choosing || review.confirming
        MouseArea { anchors.fill: parent }
        Rectangle {
            anchors.centerIn: parent; width: 1024; height: dialog.height + 112; border.width: 5
            Column {
                id: dialog
                x: 60; y: 56; width: 904; spacing: 24
                Text {
                    font.pixelSize: 54; font.bold: true
                    text: review.confirming ? 'Discard unsaved moves?' : 'Choose the next move'
                }
                Text {
                    visible: review.confirming; font.pixelSize: 38
                    text: 'Your saved game will not change.'
                }
                Row {
                    visible: review.confirming; spacing: 24
                    Action { width: 440; label: 'Keep trying'; onClicked: review.action({action:'keeptrying'}) }
                    Action {
                        width: 440; label: 'Discard and exit'
                        onClicked: review.action({action:'discardandexit'})
                    }
                }
                Repeater {
                    model: review.choosing ? review.choices.slice(review.choicePage * review.pageSize,
                                                                 (review.choicePage + 1) * review.pageSize) : []
                    Action {
                        required property int index
                        required property string modelData
                        objectName: 'lineChoice' + index; width: 904; label: modelData
                        onClicked: {
                            const choice = review.choicePage * review.pageSize + index
                            review.choicePage = -1
                            review.action({action:'chooseline', index:choice})
                        }
                    }
                }
                Row {
                    visible: review.choosing; spacing: 20
                    Action { width: 284; label: 'Cancel'; onClicked: review.choicePage = -1 }
                    Action {
                        width: 280; label: 'Earlier'; visible: review.choices.length > review.pageSize
                        enabled: review.choicePage > 0; onClicked: --review.choicePage
                    }
                    Action {
                        objectName: 'moreLines'; width: 300; label: 'More lines'
                        visible: review.choices.length > review.pageSize
                        enabled: (review.choicePage + 1) * review.pageSize < review.choices.length
                        onClicked: ++review.choicePage
                    }
                }
            }
        }
    }
}
