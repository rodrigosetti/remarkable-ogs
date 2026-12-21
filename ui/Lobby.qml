import QtQuick

Item {
    id: lobby
    property var session
    signal action(var intent)
    property int matchSize: 19
    readonly property string matchLabel: matchSize + '×' + matchSize
    // OGS Play/SPEED_OPTIONS.ts, live presets (minutes).
    readonly property var preset: ({9: [3, 30, 5], 13: [5, 30, 10], 19: [10, 60, 20]})[matchSize]
    Loader {
        active: !!lobby.session.pairing
        anchors.centerIn: parent
        sourceComponent: Pairing {
            details: lobby.session.pairing
            onCancel: lobby.action({action:'cancellogin'})
        }
    }
    Loader {
        active: lobby.session.screen === 'remote'; focus: active
        x: 144; y: 72; width: 1116
        sourceComponent: RemoteSetup {
            session: lobby.session
            onAction: intent => lobby.action(intent)
        }
    }
    Column {
        visible: !lobby.session.pairing && lobby.session.screen !== 'remote'
        x: 144; y: session.screen === 'lobby' ? 84 : 210; width: 1116
        spacing: session.screen === 'lobby' ? 28 : 42
        Row {
            spacing: 12
            Stone { side: 1 }
            Stone { side: 2 }
        }
        Item {
            width: parent.width; height: title.height
            Text { id: title; text: 'Goban'; font.pixelSize: 136; font.bold: true }
            Action {
                objectName: 'ogsBack'; label: 'Back to main lobby'; width: 480; height: 112
                anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
                visible: !session.local && session.screen === 'lobby'
                enabled: !session.busy
                onClicked: {
                    game.focus = false
                    game.clear()
                    lobby.action({action:'home'})
                }
            }
        }
        Rectangle { width: parent.width; height: 5; color: 'black' }
        Loader {
            active: lobby.session.screen === 'offline'; visible: active; width: parent.width
            sourceComponent: OfflineSetup {
                session: lobby.session
                onAction: intent => lobby.action(intent)
            }
        }
        Text {
            visible: session.screen !== 'offline'
            width: parent.width; font.pixelSize: 45; wrapMode: Text.Wrap; textFormat: Text.PlainText
            text: session.screen === 'signin' ? 'Online-Go.com   /   Live Go' : session.local ? 'Offline practice' : 'Signed in as ' + session.user
        }
        Text {
            visible: session.screen !== 'offline' && text.length > 0
            width: parent.width; font.pixelSize: 36; wrapMode: Text.Wrap; textFormat: Text.PlainText
            maximumLineCount: 4; elide: Text.ElideRight
            text: session.connection + (session.note ? '  ·  ' + session.note : '')
        }
        Action {
            visible: session.screen === 'signin'; width: parent.width; height: 130; primary: true
            label: session.saved ? 'Continue with saved account' : session.phone ? 'Pair with phone' : 'Sign in with OGS'
            enabled: !session.busy && !session.leaving; onClicked: lobby.action({action:'login'})
        }
        Text {
            visible: session.screen === 'signin' && !!session.phone
            width: parent.width; wrapMode: Text.Wrap; font.pixelSize: 36
            text: session.saved ? 'Your account is saved on this device. If OGS authorization expires, pair again.'
                                : 'Use your phone on the same trusted Wi-Fi to sign in. Goban will remember your account on this device.'
        }
        Action {
            visible: session.screen === 'signin' && !!session.saved
            width: parent.width; label: 'Forget saved account'; enabled: !session.busy && !session.leaving
            onClicked: lobby.action({action:'forget'})
        }
        Column {
            visible: session.screen === 'signin'; width: parent.width; spacing: 42
            Rectangle { width: parent.width; height: 3; color: 'black' }
            Row {
                spacing: 24
                Column {
                    width: 546; spacing: 22
                    Text { text: 'GNU Go on this device'; font.pixelSize: 40 }
                    Action {
                        objectName: 'offlineGame'; width: parent.width; height: 130; label: 'Offline game'
                        enabled: !session.busy; onClicked: lobby.action({action:'offline'})
                    }
                }
                Column {
                    width: 546; spacing: 22
                    Text { text: 'GTP over TCP'; font.pixelSize: 40 }
                    Action {
                        objectName: 'remoteGame'; width: parent.width; height: 130; label: 'Remote engine'
                        enabled: !session.busy; onClicked: lobby.action({action:'remote'})
                    }
                }
            }
        }
        Action {
            visible: session.local && session.screen === 'lobby'
            label: 'New practice game'; width: parent.width; primary: true
            onClicked: lobby.action({action:'practice'})
        }
        Column {
            visible: !session.local && session.screen === 'lobby'; spacing: 24; width: parent.width
            onVisibleChanged: if (visible) lobby.matchSize = session.size || 19
            Text { text: 'Resume or join an agreed game'; font.pixelSize: 42; font.bold: true }
            Text {
                width: parent.width; font.pixelSize: 34; wrapMode: Text.Wrap
                text: '9×9, 13×13 or 19×19   /   Japanese, Chinese or AGA\nLive byo-yomi or Fischer   /   Human players only'
            }
            Row {
                spacing: 24
                Rectangle {
                    border.width: 3; width: 690; height: 106
                    TextInput {
                        id: game; objectName: 'gameId'; anchors.fill: parent; anchors.margins: 20
                        font.pixelSize: 46; maximumLength: 12; inputMethodHints: Qt.ImhDigitsOnly
                        validator: RegularExpressionValidator { regularExpression: /[1-9][0-9]{0,11}/ }
                        selectByMouse: true
                        Text { visible: !game.text; font.pixelSize: 46; text: 'Game ID' }
                    }
                }
                Action { width: 402; height: 106; label: 'Open game'; enabled: game.acceptableInput && session.online && !session.busy; onClicked: lobby.action({action:'join', id:Number(game.text)}) }
            }
            Action {
                visible: !!session.active; width: parent.width; enabled: session.online && !session.busy
                label: 'Resume #' + session.active + '   ·   ' + session.activeSize + '×' + session.activeSize
                onClicked: lobby.action({action:'join',id:session.active})
            }
            Rectangle { width: parent.width; height: 3; color: 'black' }
            Text { text: 'Rated Quick Match'; font.pixelSize: 42; font.bold: true }
            BoardSizeSelector {
                objectName: 'matchBoardSize'
                selected: lobby.matchSize
                enabled: session.online && !session.busy
                onChoose: size => lobby.matchSize = size
            }
            Text {
                objectName: 'matchTerms'
                width: parent.width; font.pixelSize: 38; wrapMode: Text.Wrap
                text: lobby.matchLabel + '    /    No handicap    /    ±3 ranks\n'
                    + 'AGA preferred. Japanese rules also accepted.\n'
                    + 'Fischer preferred: ' + lobby.preset[0] + ' min + 10 s per move (' + lobby.preset[1] + ' min cap)\n'
                    + 'Also accepted: ' + lobby.preset[2] + ' min + 5 × 30 s byo-yomi'
            }
            Action {
                objectName: 'findRated'
                width: parent.width; height: 116; enabled: session.online && !session.busy; primary: true
                label: 'Find rated game'
                onClicked: lobby.action({action:'find', rated:true, size:lobby.matchSize})
            }
        }
        Text {
            visible: session.screen === 'queue'
            width: parent.width; font.pixelSize: 48; font.bold: true; wrapMode: Text.Wrap
            text: 'Rated search   ·   ' + (session.searchSizes || []).map(n => n + '×' + n).join(', ')
        }
        Action {
            objectName: 'cancelSearch'
            visible: session.screen === 'queue'; label: 'Cancel search'; width: parent.width; enabled: session.online && !session.busy
            onClicked: lobby.action({action:'cancel'})
        }
    }
}
