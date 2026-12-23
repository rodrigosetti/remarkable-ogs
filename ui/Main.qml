import QtQuick
import net.asivery.AppLoad 1.0

Rectangle {
    id: root
    objectName: 'goban'
    width: 1404; height: 1872
    signal close()
    property bool stopped: false
    function unloading() {
        if (!stopped) { stopped = true; endpoint.terminate() }
    }
    function play(point) { send({action:'play',point:point}) }
    function send(intent) {
        if (stopped) return
        if (session.boardToken) intent.boardToken = session.boardToken
        endpoint.sendMessage(1, JSON.stringify(intent))
    }
    property var session: ({ screen:'signin', busy:true, online:false, connection:'Starting', user:'', note:'',
                           mine:1, black:'', white:'', terms:'', result:'', moveNo:0, turn:1, accepted:false, local:false })
    property string screen: session.screen
    property bool inGame: ['play','scoring','result'].includes(screen)
    readonly property bool recovering: !!session.remote && !!session.disconnected && (screen === 'play' || screen === 'scoring')
    property var confirming: null
    readonly property var undo: screen === 'play' ? session.undo : null
    property var black: ({text:'--:--',periods:0,overtime:false})
    property var white: ({text:'--:--',periods:0,overtime:false})
    readonly property int paints: board.paints
    readonly property int stoneChanges: board.changes
    readonly property int clockChanges: topClock.changes + bottomClock.changes
    readonly property int preview: board.preview
    property int simulated: 0
    property int wakeups: 0
    function receive(msg) {
        switch (msg.kind) {
        case 'status':
            if (session.boardToken && msg.boardToken !== session.boardToken) {
                confirming = null
                if (!msg.boardToken) {
                    black = {text:'--:--', periods:0, overtime:false}
                    white = {text:'--:--', periods:0, overtime:false}
                }
            }
            if (msg.screen !== screen || !msg.canAct || msg.undo || msg.disconnected ||
                    (confirming && confirming.action === 'pass' && (!msg.canPlay || msg.handicapLeft)))
                confirming = null
            board.showScore(msg.score)
            session = msg; break
        case 'board': board.sync(msg.cells, msg.last, msg.size); break
        case 'delta': board.delta(msg.changes, msg.last); break
        case 'clock': if (msg.color === 1) black = msg.value; else white = msg.value; break
        case 'metrics': simulated = msg.elapsed; wakeups = msg.wakeups; break
        }
    }
    AppLoad {
        id: endpoint
        onMessageReceived: (type, contents) => { if (!root.stopped && type === 101) root.receive(JSON.parse(contents)) }
    }
    // Setting the ID registers the endpoint and can immediately deliver the first snapshot.
    Component.onCompleted: endpoint.applicationID = 'goban'
    Item {
        id: surface
        width: 1404; height: 1872; anchors.centerIn: parent
        scale: Math.min(root.width / width, root.height / height)
        Lobby { anchors.fill: parent; session: root.session; visible: !root.inGame; onAction: intent => root.send(intent) }
        Item {
            anchors.fill: parent; visible: root.inGame
            Rectangle { width: 1404; height: back.visible ? 84 : 64; color: 'black' }
            Action {
                id: back; objectName: 'backToGames'
                visible: !!session.correspondence; enabled: !!session.canBackToGames
                x: 1044; y: 4; width: 352; height: 76; label: 'Back to games'
                onClicked: root.send({action:'backtogames'})
            }
            Text {
                id: gameHeader; objectName: 'gameHeader'
                x: 48; height: back.visible ? 84 : 64; width: back.visible ? 976 : 1308
                verticalAlignment: lockStatus.visible ? Text.AlignTop : Text.AlignVCenter
                font.pixelSize: lockStatus.visible && !back.visible ? 26 : 32
                fontSizeMode: Text.HorizontalFit; minimumPixelSize: 24
                font.bold: true; color: 'white'; textFormat: Text.PlainText; elide: Text.ElideRight
                text: session.connection + '   /   ' + (screen === 'scoring' ? 'SCORING' : screen === 'result' ? 'RESULT' :
                      (session.turn === session.mine ? 'YOUR TURN' : 'THEIR TURN')) +
                      (screen === 'play' && session.opponentPassed ? '   /   OPPONENT PASSED' : '') +
                      (session.pause && !lockStatus.visible ? '   /   Paused: ' + session.pause : '') + '   /   ' +
                      (session.handicapLeft ? 'Handicap stones left: ' + session.handicapLeft :
                       session.moveNo === 1 ? '1 move' : session.moveNo + ' moves') +
                      (session.score && !session.local && !session.score.official ? '   /   ESTIMATED COUNT' : '')
            }
            Text {
                id: lockStatus
                visible: screen === 'play' && !!session.playLocked
                x: gameHeader.x; y: gameHeader.height / 2; height: gameHeader.height / 2
                verticalAlignment: Text.AlignVCenter
                font.pixelSize: 26; font.bold: true; color: 'white'; textFormat: Text.PlainText
                text: visible ? 'PLAY LOCKED   /   Paused: ' + session.pause : ''
            }
            PlayerClock {
                id: topClock; x: 48; y: back.visible ? 81 : 66
                side: 3 - session.mine; player: side === 1 ? session.black : session.white
                rank: (side === 1 ? session.blackRank : session.whiteRank) || ''
                clock: side === 1 ? root.black : root.white
                hideClock: !!session.untimed && !!session.local
                system: session.clockSystem || ''
                score: session.score
                turn: session.turn === side && screen === 'play'; uncertain: !!session.clockUncertain && screen !== 'result'
            }
            Text {
                x: 48; y: back.visible ? 193 : 183; width: 1308; height: back.visible ? 40 : 48
                font.pixelSize: 33; fontSizeMode: Text.Fit; minimumPixelSize: 23
                textFormat: Text.PlainText; elide: Text.ElideRight
                text: {
                    if (recovery.leaving) return 'Leave this game? You won’t be able to resume it.'
                    if (session.note) return session.note
                    if (root.recovering) return session.busy ? 'Reconnecting to the engine…' : 'Check the server and your connection, then reconnect.'
                    if (session.score && screen === 'result') return 'Solid squares: Black   /   Outlined squares: White   /   ×: Dead stone'
                    if (!root.undo) return session.terms
                    const moves = root.undo.count === 1 ? '1 move' : root.undo.count + ' moves'
                    return (root.undo.mine ? 'You asked to undo ' : 'Opponent asks to undo ') +
                           moves + '. This does not pause the clock.'
                }
            }
            Board {
                id: board; objectName: 'board'; y: 234
                side: session.mine; playable: !!session.canPlay && !root.confirming && !root.recovering
                scoring: screen === 'scoring' && !!session.canAct && !root.recovering
                tapToPlay: !!session.tapToPlay
                boardToken: session.boardToken
                onPlay: point => root.play(point)
                onMark: point => root.send({action:'mark',point:point})
            }
            PlayerClock {
                id: bottomClock; x: 48; y: 1638
                side: session.mine; player: side === 1 ? session.black : session.white
                rank: (side === 1 ? session.blackRank : session.whiteRank) || ''
                clock: side === 1 ? root.black : root.white
                hideClock: !!session.untimed && !!session.local
                system: session.clockSystem || ''
                score: session.score
                turn: session.turn === side && screen === 'play'; uncertain: !!session.clockUncertain && screen !== 'result'
            }
            Row {
                id: recovery
                property bool leaving: false
                x: 48; y: 1752; spacing: 24; visible: root.recovering; enabled: !session.busy
                onVisibleChanged: leaving = false
                onEnabledChanged: leaving = false
                Action {
                    width: 642; label: recovery.leaving ? 'Cancel' : 'Leave game'
                    onClicked: recovery.leaving = !recovery.leaving
                }
                Action {
                    width: 642; label: recovery.leaving ? 'Confirm leave' : 'Reconnect'; primary: true
                    onClicked: root.send({action:recovery.leaving ? 'lobby' : 'reconnect'})
                }
            }
            Action {
                x: 48; y: 1752; width: 1308; visible: !!session.syncFailed
                enabled: session.online && !session.busy; label: 'Reconnect'
                onClicked: root.send({action:'reconnect'})
            }
            Row {
                x: 48; y: 1752; spacing: 24
                visible: screen === 'play' && !root.confirming && !root.undo && !root.recovering && !session.syncFailed
                Action { width: 264; label: 'Resign'; enabled: !!session.canAct; onClicked: root.confirming = {action:'resign', confirmed:true} }
                Action { label: 'Pass'; enabled: board.playable && !session.handicapLeft && !board.hasPreview; onClicked: root.confirming = {action:'pass'} }
                Action {
                    width: 344; visible: !board.hasPreview
                    label: session.local ? 'Undo' : 'Request undo'; enabled: !!session.canUndo
                    onClicked: root.send({action:'requestundo', number:session.moveNo})
                }
                Action { width: 344; label: 'Cancel'; visible: board.hasPreview; onClicked: board.clearPreview() }
                Action {
                    width: 324; label: 'Play'; primary: true; visible: !board.tapToPlay
                    enabled: board.playable && board.hasPreview
                    onClicked: { root.play(board.preview); board.clearPreview() }
                }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: !!root.undo && !root.recovering && !session.syncFailed
                enabled: !!session.canAct
                Action {
                    width: 642; label: 'Accept undo'; visible: !!root.undo && !root.undo.mine
                    onClicked: root.send({action:'acceptundo', number:session.moveNo, count:root.undo.count})
                }
                Action {
                    width: root.undo && root.undo.mine ? 1308 : 642
                    label: root.undo && root.undo.mine ? 'Withdraw request' : 'Decline undo'
                    onClicked: root.send({action:'cancelundo', number:session.moveNo, mine:root.undo.mine})
                }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: !!root.confirming
                Action { width: 642; label: 'Keep playing'; onClicked: root.confirming = null }
                Action {
                    width: 642; primary: true
                    label: root.confirming && root.confirming.action === 'pass' ? 'Confirm pass' : 'Confirm resignation'
                    onClicked: {
                        const intent = root.confirming
                        root.confirming = null
                        root.send(intent)
                    }
                }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: screen === 'scoring' && !root.recovering && !session.syncFailed
                Action { width: 642; label: 'Reject & resume'; enabled: !!session.canAct; onClicked: root.send({action:'reject'}) }
                Action { width: 642; label: session.accepted ? 'Accepted' : 'Accept score'; primary: true; enabled: !!session.canAct && !session.accepted; onClicked: root.send({action:'accept', proposal:session.proposal}) }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: screen === 'result'
                Text { width: back.visible ? 1308 : 890; height: 100; verticalAlignment: Text.AlignVCenter; font.pixelSize: 56; font.bold: true; fontSizeMode: Text.Fit; textFormat: Text.PlainText; text: session.result }
                Action { visible: !back.visible; width: 394; label: 'Lobby'; primary: true; onClicked: root.send({action:'lobby'}) }
            }
        }
    }
}
