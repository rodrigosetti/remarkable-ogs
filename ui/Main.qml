pragma ComponentBehavior: Bound
import QtQuick
import net.asivery.AppLoad 1.0

Rectangle {
    id: root
    objectName: 'goban'
    width: 1404; height: 1872
    signal close()
    property bool stopped: false
    function unloading(): void {
        if (!stopped) { stopped = true; endpoint.terminate() }
    }
    function play(point: int): void { send({action:'play',point:point}) }
    // AppLoad exchanges JSON. Keep intents, status and clock snapshots as JS
    // objects, including the optional fields specific to each action or screen.
    function send(intent: var): void {
        if (stopped) return
        if (session.boardToken) intent.boardToken = session.boardToken
        endpoint.sendMessage(1, JSON.stringify(intent))
    }
    property var session: ({ screen:'signin', busy:true, online:false, connection:'Starting', user:'', note:'',
                           mine:1, black:'', white:'', terms:'', result:'', moveNo:0, turn:1, accepted:false, local:false })
    readonly property string screen: session.screen
    readonly property bool inGame: ['play','scoring','result'].includes(screen)
    readonly property bool reviewing: screen === 'review'
    readonly property bool recovering: !!session.remote && !!session.disconnected && (screen === 'play' || screen === 'scoring')
    property string confirming: ''
    readonly property var undo: screen === 'play' ? session.undo : null
    property var black: ({text:'--:--',periods:0,overtime:false})
    property var white: ({text:'--:--',periods:0,overtime:false})
    readonly property int paints: board.paints
    readonly property int stoneChanges: board.changes
    readonly property int clockChanges: topClock.changes + bottomClock.changes
    readonly property int preview: board.preview
    property int simulated: 0
    property int wakeups: 0
    function receive(msg: var): void {
        switch (msg.kind) {
        case 'status':
            if (session.boardToken && msg.boardToken !== session.boardToken) {
                confirming = ''
                if (!msg.boardToken) {
                    black = {text:'--:--', periods:0, overtime:false}
                    white = {text:'--:--', periods:0, overtime:false}
                }
            }
            if (msg.screen !== screen || !msg.canAct || msg.undo || msg.disconnected ||
                    (confirming === 'pass' && (!msg.canPlay || msg.handicapLeft)))
                confirming = ''
            if (msg.proposal !== session.proposal) board.clearPreview()
            if (msg.review) {
                // Account updates can repeat a position during a trial gesture.
                // A pass still changes the position even if every cell matches.
                if (!session.review || msg.size !== session.size || msg.moveNo !== session.moveNo ||
                        msg.turn !== session.turn || msg.review.last !== session.review.last ||
                        msg.review.cells.some((cell, i) => cell !== session.review.cells[i]))
                    board.sync(msg.review.cells, msg.review.last ?? -1, msg.size)
            } else board.showScore(msg.score)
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
    component GameClock: PlayerClock {
        x: 48
        player: side === 1 ? root.session.black : root.session.white
        rank: (side === 1 ? root.session.blackRank : root.session.whiteRank) || ''
        clock: side === 1 ? root.black : root.white
        hideClock: !!root.session.untimed && !!root.session.local
        system: root.session.clockSystem || ''
        score: root.session.score
        turn: root.session.turn === side && root.screen === 'play'
        uncertain: !!root.session.clockUncertain && root.screen !== 'result'
    }
    Item {
        id: surface
        width: 1404; height: 1872; anchors.centerIn: parent
        scale: Math.min(root.width / width, root.height / height)
        Lobby {
            anchors.fill: parent; session: root.session; visible: !root.inGame && root.screen !== 'review'
            onAction: intent => root.send(intent)
        }
        Repeater {
            model: root.reviewing ? 1 : 0
            Review {
                anchors.fill: parent; z: 1; session: root.session; grid: board
                onAction: intent => root.send(intent)
            }
        }
        Board {
            id: board; objectName: 'board'; y: 234
            x: (parent.width - width) / 2; width: root.reviewing ? 1280 : 1404
            visible: root.inGame || root.reviewing
            side: root.reviewing ? root.session.turn : root.session.mine
            annotations: root.reviewing ? root.session.review.marks : null
            annotating: root.reviewing && !!root.session.review.annotating
            playable: root.reviewing ? !annotating && !root.session.review.confirmingExit
                                  : root.screen === 'play' && !!root.session.canPlay && !root.confirming && !root.recovering
            scoring: root.screen === 'scoring' && !!root.session.canAct && !root.recovering
            showCoordinates: !!root.session.showCoordinates
            tapToPlay: root.reviewing || !!root.session.tapToPlay
            stoneNavigation: root.reviewing && board.playable && root.session.review.trialCount === 0
            boardToken: root.session.boardToken || 0
            onStoneTap: point => root.send({action:'jumptostone', point:point})
            onPlay: point => {
                if (root.reviewing) root.send({action:'trialstone', point:point})
                else root.play(point)
            }
            onMark: point => root.send({action:'mark',point:point})
        }
        Item {
            anchors.fill: parent; visible: root.inGame
            Rectangle { width: 1404; height: back.visible ? 84 : 64; color: 'black' }
            Action {
                id: back; objectName: 'backToGames'
                visible: !!root.session.correspondence; enabled: !!root.session.canBackToGames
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
                text: root.session.connection + '   /   ' + (root.screen === 'scoring' ? 'SCORING' : root.screen === 'result' ? 'RESULT' :
                      (root.session.turn === root.session.mine ? 'YOUR TURN' : 'THEIR TURN')) +
                      (root.screen === 'play' && root.session.opponentPassed ? '   /   OPPONENT PASSED' : '') +
                      (root.session.pause && !lockStatus.visible ? '   /   Paused: ' + root.session.pause : '') + '   /   ' +
                      (root.session.handicapLeft ? 'Handicap stones left: ' + root.session.handicapLeft :
                       root.session.moveNo === 1 ? '1 move' : root.session.moveNo + ' moves') +
                      (root.session.score && !root.session.local && !root.session.score.official ? '   /   ESTIMATED COUNT' : '')
            }
            Text {
                id: lockStatus
                visible: root.screen === 'play' && !!root.session.playLocked
                x: gameHeader.x; y: gameHeader.height / 2; height: gameHeader.height / 2
                verticalAlignment: Text.AlignVCenter
                font.pixelSize: 26; font.bold: true; color: 'white'; textFormat: Text.PlainText
                text: visible ? 'PLAY LOCKED   /   Paused: ' + root.session.pause : ''
            }
            GameClock { id: topClock; y: back.visible ? 81 : 66; side: 3 - root.session.mine }
            Text {
                x: 48; y: back.visible ? 193 : 183; width: 1308; height: back.visible ? 40 : 48
                font.pixelSize: 33; fontSizeMode: Text.Fit; minimumPixelSize: 23
                textFormat: Text.PlainText; elide: Text.ElideRight
                text: {
                    if (recovery.leaving) return 'Leave this game? You won’t be able to resume it.'
                    if (root.session.note) return root.session.note
                    if (root.recovering) return root.session.busy ? 'Reconnecting to the engine…' : 'Check the server and your connection, then reconnect.'
                    if (root.session.score && root.screen === 'result') return 'Solid squares: Black   /   Outlined squares: White   /   ×: Dead stone'
                    if (!root.undo) return root.session.terms
                    const moves = root.undo.count === 1 ? '1 move' : root.undo.count + ' moves'
                    return (root.undo.mine ? 'You asked to undo ' : 'Opponent asks to undo ') +
                           moves + '. This does not pause the clock.'
                }
            }
            GameClock { id: bottomClock; y: 1638; side: root.session.mine }
            Row {
                id: recovery
                property bool leaving: false
                x: 48; y: 1752; spacing: 24; visible: root.recovering; enabled: !root.session.busy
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
                x: 48; y: 1752; width: 1308; visible: !!root.session.syncFailed
                enabled: root.session.online && !root.session.busy; label: 'Reconnect'
                onClicked: root.send({action:'reconnect'})
            }
            Row {
                x: 48; y: 1752; spacing: 24
                visible: root.screen === 'play' && !root.confirming && !root.undo && !root.recovering && !root.session.syncFailed
                Action { width: 264; label: 'Resign'; enabled: !!root.session.canAct; onClicked: root.confirming = 'resign' }
                Action { label: 'Pass'; enabled: board.playable && !root.session.handicapLeft && !board.hasPreview; onClicked: root.confirming = 'pass' }
                Action {
                    width: 344; visible: !board.hasPreview
                    label: root.session.local ? 'Undo' : 'Request undo'; enabled: !!root.session.canUndo
                    onClicked: root.send({action:'requestundo', number:root.session.moveNo})
                }
                Action { width: 344; label: 'Cancel'; visible: board.hasPreview; onClicked: board.clearPreview() }
                Action {
                    width: 324; label: 'Play'; primary: true; visible: !board.tapToPlay
                    enabled: board.playable && board.hasPreview
                    onClicked: { root.play(board.preview); board.clearPreview() }
                }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: !!root.undo && !root.recovering && !root.session.syncFailed
                enabled: !!root.session.canAct
                Action {
                    width: 642; label: 'Accept undo'; visible: !!root.undo && !root.undo.mine
                    onClicked: root.send({action:'acceptundo', number:root.session.moveNo, count:root.undo.count})
                }
                Action {
                    width: root.undo && root.undo.mine ? 1308 : 642
                    label: root.undo && root.undo.mine ? 'Withdraw request' : 'Decline undo'
                    onClicked: root.send({action:'cancelundo', number:root.session.moveNo, mine:root.undo.mine})
                }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: !!root.confirming
                Action { width: 642; label: 'Keep playing'; onClicked: root.confirming = '' }
                Action {
                    width: 642; primary: true
                    label: root.confirming === 'pass' ? 'Confirm pass' : 'Confirm resignation'
                    onClicked: {
                        const action = root.confirming
                        root.confirming = ''
                        root.send(action === 'resign' ? {action:'resign', confirmed:true} : {action:'pass'})
                    }
                }
            }
            Row {
                x: 48; y: 1752; spacing: 24; visible: root.screen === 'scoring' && !root.recovering && !root.session.syncFailed
                Action { width: 642; label: 'Reject & resume'; enabled: !!root.session.canAct; onClicked: root.send({action:'reject'}) }
                Action { width: 642; label: root.session.accepted ? 'Accepted' : 'Accept score'; primary: true; enabled: !!root.session.canAct && !root.session.accepted; onClicked: root.send({action:'accept', proposal:root.session.proposal}) }
            }
            Row {
                x: 48; y: 1752; width: 1308; spacing: 24; visible: root.screen === 'result'
                Text {
                    objectName: 'resultText'
                    width: parent.width - (saveResult.visible ? saveResult.width + 24 : 0)
                           - (exitResult.visible ? exitResult.width + 24 : 0)
                    height: 100; verticalAlignment: Text.AlignVCenter
                    font.pixelSize: 56; minimumPixelSize: 24; font.bold: true
                    fontSizeMode: Text.HorizontalFit; elide: Text.ElideRight
                    textFormat: Text.PlainText; text: root.session.result
                }
                Action {
                    id: saveResult; objectName: 'saveResult'
                    visible: typeof root.session.resultSaved === 'boolean'
                    width: 328; primary: true; label: root.session.resultSaved ? 'Review game' : 'Save game'
                    onClicked: root.send({action:root.session.resultSaved ? 'reviewsavedgame' : 'savegame'})
                }
                Action {
                    id: exitResult; objectName: 'exitResult'
                    visible: !back.visible; width: 192; primary: !saveResult.visible; label: 'Lobby'
                    onClicked: root.send({action:'lobby'})
                }
            }
        }
    }
}
