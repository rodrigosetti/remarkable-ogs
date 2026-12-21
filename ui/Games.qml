import QtQuick

Item {
    id: games
    required property var session
    signal action(var intent)
    readonly property var roster: session.roster
    readonly property bool live: session.screen === 'live'
    readonly property bool available: session.online && !session.busy
    readonly property bool retry: roster.state === 'error' || roster.state === 'stale'
    readonly property bool quickMatch: live && roster.state === 'empty'
    readonly property int margin: 60
    readonly property int span: width - 2 * margin

    function page(number) { action({action:'games', live:live, page:number}) }
    function remaining(row, now) {
        if (row.paused) return 'Paused'
        if (row.untimed) return 'Untimed'
        if (!row.deadlineMs) return 'Time unknown'
        const minutes = Math.floor((row.deadlineMs - now) / 60000)
        if (minutes < 1) return '<1 min'
        if (minutes < 60) return minutes + ' min'
        const hours = Math.floor(minutes / 60)
        if (hours < 24) return hours + 'h ' + minutes % 60 + 'm'
        return Math.floor(hours / 24) + 'd ' + hours % 24 + 'h'
    }
    property double now: Date.now()
    Timer {
        running: games.visible && games.roster.rows.some(row => !!row.deadlineMs)
        repeat: true; interval: 60000
        onTriggered: games.now = Date.now()
    }
    onRosterChanged: now = Date.now()

    Action {
        objectName: 'gamesBack'; x: games.margin; y: 48; width: session.canBackToGames ? 336 : 240
        label: session.canBackToGames ? 'Back to games' : 'Back'
        enabled: !session.busy || !!session.canBackToGames
        onClicked: games.action({action:session.canBackToGames ? 'backtogames' : 'lobby'})
    }
    Text {
        anchors.horizontalCenter: parent.horizontalCenter; y: 48; height: 100
        verticalAlignment: Text.AlignVCenter; font.pixelSize: 58; font.bold: true
        text: games.live ? 'Play live' : 'Correspondence'
    }
    Action {
        objectName: 'refresh'; x: parent.width - games.margin - width; y: 48; width: 240
        label: games.retry ? 'Retry' : 'Refresh'
        enabled: games.available && !games.roster.refreshing
        onClicked: games.action({action:'refresh'})
    }
    Text {
        x: games.margin; y: 180; width: games.span; font.pixelSize: 40; font.bold: true
        visible: games.roster.count > 0 || games.roster.state === 'empty'
        text: games.live ? (games.roster.count ? games.roster.count + ' to resume' : '')
                         : games.roster.attention + ' need attention   /   ' + games.roster.count + ' total'
    }
    Text {
        objectName: 'gamesStatus'; x: games.margin; y: 236; width: games.span; height: 68
        font.pixelSize: 35; minimumPixelSize: 28; fontSizeMode: Text.Fit; textFormat: Text.PlainText
        wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight
        text: {
            if (games.session.note) return games.session.note
            if (games.roster.refreshing) return 'Loading games…'
            switch (games.roster.state) {
            case 'error': return 'Could not load games. Tap Retry to try again.'
            case 'stale': return 'Games may be out of date. Tap Retry to update.'
            case 'empty': return games.live ? 'No live games in progress.' : 'No current correspondence games.'
            default: return games.live ? 'Resume a game to continue playing.' : 'Tap a game to open it, even while waiting.'
            }
        }
    }
    Column {
        x: games.margin; y: 318; width: games.span
        Repeater {
            model: games.roster.rows
            Item {
                id: entry
                required property int index
                required property var modelData
                readonly property var row: modelData
                objectName: 'gameRow' + index
                width: games.span; height: 173
                enabled: games.available && !!row.canOpen
                Rectangle { width: parent.width; height: 3; color: 'black' }
                Text {
                    x: 0; y: 17; width: 685; height: 58; font.pixelSize: 45; font.bold: true
                    textFormat: Text.PlainText; elide: Text.ElideRight; maximumLineCount: 1
                    text: entry.row.opponent || 'Unknown opponent'
                }
                Text {
                    x: 704; y: 21; width: 330; font.pixelSize: 38; font.bold: !!entry.row.action
                    text: entry.row.action === 'move' ? 'Your turn' : entry.row.action === 'score' ? 'Needs scoring' : 'Waiting'
                }
                Text {
                    y: 93; width: 685; font.pixelSize: 35; elide: Text.ElideRight
                    fontSizeMode: Text.HorizontalFit; minimumPixelSize: 28
                    text: (entry.row.mine === 1 ? 'Black' : entry.row.mine === 2 ? 'White' : '—') + '   ·   '
                        + (entry.row.width || '—') + '×' + (entry.row.height || '—') + '   ·   Move '
                        + (entry.row.moveNo == null ? '—' : entry.row.moveNo) + '   ·   '
                        + (entry.row.ranked == null ? 'Rating unknown' : entry.row.ranked ? 'Rated' : 'Unrated')
                }
                Text {
                    x: 704; y: 93; width: entry.row.canOpen ? 330 : 580; font.pixelSize: 35; textFormat: Text.PlainText
                    fontSizeMode: Text.HorizontalFit; minimumPixelSize: 28; elide: Text.ElideRight
                    text: entry.row.canOpen ? games.remaining(entry.row, games.now) : (entry.row.needsOgs || 'Incomplete game') + ' · Use OGS'
                }
                Rectangle {
                    visible: !!entry.row.canOpen; anchors.right: parent.right; y: 32; height: 108; width: 224
                    border.width: entry.enabled ? 4 : 1; color: tap.pressed ? 'black' : 'white'
                    Text {
                        anchors.centerIn: parent; font.pixelSize: 38; font.bold: entry.enabled
                        color: tap.pressed ? 'white' : 'black'; text: games.live ? 'Resume' : 'Open'
                    }
                }
                MouseArea {
                    id: tap
                    anchors.fill: parent
                    // A page slot can acquire a different game while the finger is down.
                    property var pressedId
                    onPressed: pressedId = entry.row.id
                    onClicked: if (pressedId === entry.row.id) games.action({action:'open', id:pressedId})
                }
            }
        }
    }
    Row {
        visible: games.roster.pages > 1; enabled: !games.session.busy
        x: games.margin; y: 1726; spacing: 24
        Action {
            objectName: 'previousPage'; label: 'Previous'; enabled: games.roster.page > 0
            onClicked: games.page(games.roster.page - 1)
        }
        Text {
            width: games.span - 656; height: 100; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 38; text: 'Page ' + (games.roster.page + 1) + ' of ' + games.roster.pages
        }
        Action {
            objectName: 'nextPage'; label: 'Next'; enabled: games.roster.page + 1 < games.roster.pages
            onClicked: games.page(games.roster.page + 1)
        }
    }
    Column {
        id: match
        visible: games.quickMatch; x: 144; y: 390; width: 1116; spacing: 42
        property int size: games.session.size
        // OGS Play/SPEED_OPTIONS.ts, live presets (minutes).
        readonly property var preset: ({9: [3, 30, 5], 13: [5, 30, 10], 19: [10, 60, 20]})[size]
        Text { text: 'Rated Quick Match'; font.pixelSize: 54; font.bold: true }
        BoardSizeSelector {
            objectName: 'matchBoardSize'; selected: match.size; enabled: games.available
            onChoose: size => match.size = size
        }
        Text {
            objectName: 'matchTerms'
            width: parent.width; font.pixelSize: 38; wrapMode: Text.Wrap
            text: match.size + '×' + match.size + '    /    No handicap    /    ±3 ranks\n'
                + 'AGA preferred. Japanese rules also accepted.\n'
                + 'Fischer preferred: ' + match.preset[0] + ' min + 10 s per move (' + match.preset[1] + ' min cap)\n'
                + 'Also accepted: ' + match.preset[2] + ' min + 5 × 30 s byo-yomi'
        }
        Action {
            objectName: 'findRated'; label: 'Find rated game'; primary: true
            width: parent.width; height: 126; enabled: games.available
            onClicked: games.action({action:'find', rated:true, size:match.size})
        }
    }
}
