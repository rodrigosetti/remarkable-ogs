// Decode the screen-specific settings in the status snapshot when a form opens.
pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: lobby
    required property var session
    signal action(var intent)
    readonly property bool browsing: session.screen === 'live' || (session.screen === 'lobby' && !session.local)
    // Qt 6.4 Loader creates a new context for sourceComponent. A zero-or-one
    // Repeater keeps these pages lazy and creates them in their bound context.
    Repeater {
        model: lobby.session.screen === 'library' ? 1 : 0
        GameLibrary {
            anchors.fill: parent
            session: lobby.session
            onAction: intent => lobby.action(intent)
        }
    }
    Repeater {
        model: lobby.browsing ? 1 : 0
        Games {
            anchors.fill: parent
            session: lobby.session
            onAction: intent => lobby.action(intent)
        }
    }
    Repeater {
        model: lobby.session.pairing ? 1 : 0
        Pairing {
            anchors.centerIn: parent
            modules: lobby.session.pairing?.modules || ''
            callback: lobby.session.pairing?.callback || ''
            onCancel: lobby.action({action:'cancellogin'})
        }
    }
    Repeater {
        model: lobby.session.screen === 'remote' ? 1 : 0
        RemoteSetup {
            x: 144; y: 72; width: 1116; focus: true
            busy: lobby.session.busy
            note: lobby.session.note
            Component.onCompleted: {
                address = lobby.session.host
                portText = String(lobby.session.port)
                const saved = lobby.session.options
                opponent = saved.opponent
                rank = saved.rank
                year = saved.year
                side = saved.color
                variety = saved.variety
                resign = saved.resign
                size = lobby.session.size
            }
            onAction: intent => lobby.action(intent)
        }
    }
    Repeater {
        model: lobby.session.screen === 'settings' ? 1 : 0
        Settings {
            x: 144; y: 84; width: 1116
            tapToPlay: !!lobby.session.preferences?.['tap-to-play']
            showCoordinates: !!lobby.session.showCoordinates
            autoAdvance: !!lobby.session.preferences?.['auto-advance']
            note: lobby.session.note || ''
            onAction: intent => lobby.action(intent)
        }
    }
    Column {
        visible: !lobby.session.pairing && lobby.session.screen !== 'remote'
                 && lobby.session.screen !== 'settings' && lobby.session.screen !== 'library' && !lobby.browsing
        x: 144; y: lobby.session.screen === 'lobby' ? 84 : 210; width: 1116
        spacing: lobby.session.screen === 'lobby' ? 28 : 42
        Row {
            spacing: 12
            Stone { side: 1 }
            Stone { side: 2 }
        }
        Text { text: 'Goban'; font.pixelSize: 136; font.bold: true }
        Rectangle { width: parent.width; height: 5; color: 'black' }
        Repeater {
            model: lobby.session.screen === 'offline' ? 1 : 0
            OfflineSetup {
                width: parent.width
                enabled: !lobby.session.busy
                note: lobby.session.note
                Component.onCompleted: {
                    level = lobby.session.level
                    size = lobby.session.size
                }
                onAction: intent => lobby.action(intent)
            }
        }
        PlayerLabel {
            visible: lobby.session.screen !== 'offline'
            width: parent.width; font.pixelSize: 45
            player: lobby.session.screen === 'signin' ? 'online-go.com' : lobby.session.local ? 'Offline practice' : 'Signed in as ' + lobby.session.user
            rank: lobby.session.screen === 'signin' || lobby.session.local ? '' : lobby.session.userRank || ''
        }
        Text {
            visible: lobby.session.screen !== 'offline' && text.length > 0
            width: parent.width; font.pixelSize: 36; wrapMode: Text.Wrap; textFormat: Text.PlainText
            maximumLineCount: 4; elide: Text.ElideRight
            text: lobby.session.connection && lobby.session.note ? lobby.session.connection + '  ·  ' + lobby.session.note
                                                                 : lobby.session.connection || lobby.session.note || ''
        }
        Action {
            objectName: 'signIn'
            visible: lobby.session.screen === 'signin'; width: parent.width; height: 130; primary: true
            label: lobby.session.savedName ? 'Sign in as ' + lobby.session.savedName
                 : lobby.session.saved ? 'Sign in with saved account' : lobby.session.phone ? 'Pair with phone' : 'Sign in with OGS'
            enabled: !lobby.session.busy && !lobby.session.leaving; onClicked: lobby.action({action:'login'})
        }
        Text {
            visible: lobby.session.screen === 'signin' && !!lobby.session.phone
            width: parent.width; wrapMode: Text.Wrap; font.pixelSize: 36
            text: lobby.session.saved ? 'No phone needed unless OGS asks you to pair again.'
                                      : 'Use your phone on the same trusted Wi-Fi to sign in. Goban will remember your account on this device.'
        }
        Action {
            visible: lobby.session.screen === 'signin' && !!lobby.session.saved
            width: parent.width; label: 'Forget saved account'; enabled: !lobby.session.busy && !lobby.session.leaving
            onClicked: lobby.action({action:'forget'})
        }
        Column {
            visible: lobby.session.screen === 'signin'; width: parent.width; spacing: 42
            Rectangle { width: parent.width; height: 3; color: 'black' }
            Row {
                spacing: 24
                Column {
                    width: 546; spacing: 22
                    Text { text: 'GNU Go on this device'; font.pixelSize: 40 }
                    Action {
                        objectName: 'offlineGame'; width: parent.width; height: 130; label: 'Offline game'
                        enabled: !lobby.session.busy; onClicked: lobby.action({action:'offline'})
                    }
                }
                Column {
                    width: 546; spacing: 22
                    Text { text: 'GTP over TCP'; font.pixelSize: 40 }
                    Action {
                        objectName: 'remoteGame'; width: parent.width; height: 130; label: 'Remote engine'
                        enabled: !lobby.session.busy; onClicked: lobby.action({action:'remote'})
                    }
                }
            }
            Row {
                spacing: 24
                Action {
                    objectName: 'openLibrary'; width: 546; label: 'Game Library'
                    enabled: !lobby.session.busy && !lobby.session.leaving
                    onClicked: lobby.action({action:'library'})
                }
                Action {
                    objectName: 'openSettings'; width: 546; label: 'Settings'
                    enabled: !lobby.session.busy && !lobby.session.leaving
                    onClicked: lobby.action({action:'settings'})
                }
            }
        }
        Action {
            visible: lobby.session.local && lobby.session.screen === 'lobby'
            label: 'New practice game'; width: parent.width; primary: true
            onClicked: lobby.action({action:'practice'})
        }
        Text {
            visible: lobby.session.screen === 'queue'
            width: parent.width; font.pixelSize: 48; font.bold: true; wrapMode: Text.Wrap
            text: 'Rated search   ·   ' + (lobby.session.searchSizes || []).map(n => n + '×' + n).join(', ')
        }
        Action {
            objectName: 'cancelSearch'
            visible: lobby.session.screen === 'queue'; label: 'Cancel search'; width: parent.width; enabled: lobby.session.online && !lobby.session.busy
            onClicked: lobby.action({action:'cancel'})
        }
    }
}
