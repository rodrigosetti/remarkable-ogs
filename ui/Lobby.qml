import QtQuick

Item {
    id: lobby
    property var session
    signal action(var intent)
    readonly property bool browsing: session.screen === 'live' || session.screen === 'correspondence'
    Loader {
        anchors.fill: parent
        active: lobby.browsing
        sourceComponent: Games {
            session: lobby.session
            onAction: intent => lobby.action(intent)
        }
    }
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
    Loader {
        active: lobby.session.screen === 'settings'
        x: 144; y: 84; width: 1116
        sourceComponent: Settings {
            session: lobby.session
            onAction: intent => lobby.action(intent)
        }
    }
    Column {
        visible: !lobby.session.pairing && lobby.session.screen !== 'remote'
                 && lobby.session.screen !== 'settings' && !lobby.browsing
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
                onClicked: lobby.action({action:'home'})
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
        PlayerLabel {
            visible: session.screen !== 'offline'
            width: parent.width; font.pixelSize: 45
            player: session.screen === 'signin' ? 'online-go.com' : session.local ? 'Offline practice' : 'Signed in as ' + session.user
            rank: session.screen === 'signin' || session.local ? '' : session.userRank || ''
        }
        Text {
            visible: session.screen !== 'offline' && text.length > 0
            width: parent.width; font.pixelSize: 36; wrapMode: Text.Wrap; textFormat: Text.PlainText
            maximumLineCount: 4; elide: Text.ElideRight
            text: session.connection && session.note ? session.connection + '  ·  ' + session.note
                                                     : session.connection || session.note || ''
        }
        Action {
            objectName: 'signIn'
            visible: session.screen === 'signin'; width: parent.width; height: 130; primary: true
            label: session.savedName ? 'Sign in as ' + session.savedName
                 : session.saved ? 'Sign in with saved account' : session.phone ? 'Pair with phone' : 'Sign in with OGS'
            enabled: !session.busy && !session.leaving; onClicked: lobby.action({action:'login'})
        }
        Text {
            visible: session.screen === 'signin' && !!session.phone
            width: parent.width; wrapMode: Text.Wrap; font.pixelSize: 36
            text: session.saved ? 'No phone needed unless OGS asks you to pair again.'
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
            Action {
                objectName: 'openSettings'; width: parent.width; label: 'Settings'
                enabled: !session.busy && !session.leaving
                onClicked: lobby.action({action:'settings'})
            }
        }
        Action {
            visible: session.local && session.screen === 'lobby'
            label: 'New practice game'; width: parent.width; primary: true
            onClicked: lobby.action({action:'practice'})
        }
        Column {
            id: choices
            visible: !session.local && session.screen === 'lobby'; spacing: 26; width: parent.width
            readonly property var roster: session.roster
            readonly property string freshness: !roster ? '' : roster.refreshing ? 'Checking games…'
                : roster.state === 'error' ? 'Could not load games. Retry inside either list.'
                : roster.state === 'stale' ? 'Games may be out of date.' : ''
            Text { font.pixelSize: 36; text: choices.freshness; visible: !!text }
            Action {
                objectName: 'playLive'; width: parent.width; height: 136
                label: 'Play live'; enabled: !session.busy
                onClicked: lobby.action({action:'games', live:true, page:0})
            }
            Text {
                width: parent.width; font.pixelSize: 38; horizontalAlignment: Text.AlignHCenter
                text: choices.roster && choices.roster.liveCount ? choices.roster.liveCount + ' to resume'
                      : 'Rated Quick Match or resume a live game'
            }
            Item { width: 1; height: 38 }
            Action {
                objectName: 'correspondence'; width: parent.width; height: 136
                label: 'Correspondence'; enabled: !session.busy
                onClicked: lobby.action({action:'games', live:false, page:0})
            }
            Text {
                width: parent.width; font.pixelSize: 38; horizontalAlignment: Text.AlignHCenter
                text: !choices.roster || choices.roster.state === 'error' ? 'Current games'
                      : choices.roster.attention + ' need attention   /   ' + choices.roster.correspondenceCount + ' total'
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
