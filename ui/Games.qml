// Each roster page is an IPC snapshot. Row objects vary by game and availability.
pragma ComponentBehavior: Bound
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
    readonly property int rowHeight: 173

    function page(number: int): void { action({action:'page', page:number}) }
    function remaining(row: var, now: double): string {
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
        objectName: 'gamesBack'; visible: games.live
        x: games.margin; y: 48; width: 240
        label: 'Back'; enabled: !games.session.busy
        onClicked: games.action({action:'lobby'})
    }
    Item {
        visible: !games.live
        x: games.margin; y: 48; width: games.span; height: 100
        Text {
            text: 'OGS'; width: 150; height: parent.height
            verticalAlignment: Text.AlignVCenter; font.pixelSize: 58; font.bold: true
        }
        PlayerLabel {
            x: 156; width: parent.width - x - home.width - 32; height: parent.height
            verticalAlignment: Text.AlignVCenter; font.pixelSize: 44
            player: games.session.user || ''; rank: games.session.userRank || ''
        }
        Action {
            id: home
            objectName: 'ogsBack'; width: 440; anchors.right: parent.right
            label: games.session.canBackToGames ? 'Back to games' : 'Back to main lobby'
            enabled: !games.session.busy || !!games.session.canBackToGames
            onClicked: games.action({action:games.session.canBackToGames ? 'backtogames' : 'home'})
        }
    }
    Action {
        objectName: 'playLive'; visible: !games.live
        x: games.margin; y: 172; width: games.span; height: 112
        label: games.roster.liveCount ? 'Resume live game' : 'Play live'
        primary: true; enabled: !games.session.busy
        onClicked: games.action({action:'live'})
    }
    Text {
        x: games.live ? (parent.width - width) / 2 : games.margin
        y: games.live ? 48 : 314; height: games.live ? 100 : 66
        verticalAlignment: Text.AlignVCenter; font.pixelSize: 58; font.bold: true
        text: games.live ? 'Play live' : 'Correspondence'
    }
    Action {
        objectName: 'refresh'; x: parent.width - games.margin - width; y: games.live ? 48 : 310; width: 240
        label: games.retry ? 'Retry' : 'Refresh'
        enabled: games.available && !games.roster.refreshing
        onClicked: games.action({action:'refresh'})
    }
    Text {
        x: games.margin; y: games.live ? 180 : 379
        width: games.span; font.pixelSize: 40; font.bold: true
        visible: games.roster.count > 0 || games.roster.state === 'empty'
        text: games.live ? (games.roster.count ? games.roster.count + ' to resume' : '')
                         : games.roster.attention + ' need attention   /   ' + games.roster.count + ' total'
    }
    Text {
        objectName: 'gamesStatus'; x: games.margin; y: games.live ? 236 : 426; width: games.span; height: 68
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
    Item {
        id: list
        x: games.margin; y: games.live ? 318 : 494; width: games.span; height: rows.length * games.rowHeight
        readonly property var rows: games.roster.rows
        property var entries: []
        property bool ready: false

        // IPC replaces the page as a whole. Reuse delegates by ID across slots.
        function sync(): void {
            const next = []
            for (let slot = 0; slot < rows.length; ++slot) {
                const row = rows[slot]
                const entry = entries.find(item => item.row.id === row.id)
                if (entry) {
                    entry.row = row
                    entry.slot = slot
                    next.push(entry)
                } else {
                    next.push(gameRow.createObject(list, {row: row, slot: slot}))
                }
            }
            for (const entry of entries) {
                if (next[entry.slot] === entry) continue
                entry.slot = -1 // Retire the slot name before deferred deletion.
                entry.visible = false
                entry.destroy()
            }
            entries = next
        }

        onRowsChanged: if (ready) sync()
        Component.onCompleted: { ready = true; sync() }
    }
    Component {
        id: gameRow
        Item {
            id: entry
            required property int slot
            required property var row
            objectName: 'gameRow' + slot
            y: slot * height; width: games.span; height: games.rowHeight
            enabled: games.available && !!row.canOpen
            Rectangle { width: parent.width; height: 3; color: 'black' }
            PlayerLabel {
                x: 0; y: 17; width: 685; height: 58; font.pixelSize: 45; font.bold: true
                player: entry.row.opponent || 'Unknown opponent'
                rank: entry.row.opponent ? entry.row.opponentRank || '' : ''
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
                objectName: 'gameTiming'
                x: 704; y: 93; height: 70
                width: entry.row.canOpen ? 330 : (preview.active ? preview.x - x - 20 : entry.width - x)
                font.pixelSize: 35; textFormat: Text.PlainText
                fontSizeMode: Text.HorizontalFit; minimumPixelSize: 28; elide: Text.ElideRight
                wrapMode: !entry.row.canOpen && preview.active ? Text.Wrap : Text.NoWrap
                maximumLineCount: 2
                text: entry.row.canOpen ? games.remaining(entry.row, games.now) : (entry.row.needsOgs || 'Incomplete game') + ' · Use OGS'
            }
            Repeater {
                id: preview
                readonly property bool active: !games.live && !!entry.row.preview
                model: active ? 1 : 0
                anchors.right: parent.right; width: 144
                Canvas {
                    objectName: 'gamePreview'
                    x: preview.x; y: 15; width: preview.width; height: width
                    readonly property string cells: entry.row.preview || ''
                    onCellsChanged: requestPaint()
                    onPaint: {
                        const size = Math.sqrt(cells.length)
                        const pitch = width / (size + 0.5)
                        const inset = 0.75 * pitch
                        const length = (size - 1) * pitch
                        const g = getContext('2d')
                        g.fillStyle = 'white'
                        g.fillRect(0, 0, width, height)
                        g.fillStyle = 'black'
                        for (let n = 0; n < size; ++n) {
                            const p = inset + n * pitch - 0.5
                            g.fillRect(p, inset - 0.5, 1, length + 1)
                            g.fillRect(inset - 0.5, p, length + 1, 1)
                        }

                        function disk(x, y, radius) {
                            g.beginPath()
                            g.arc(x, y, radius, 0, Math.PI * 2)
                            g.fill()
                        }

                        const radius = 0.45 * pitch
                        for (let i = 0; i < cells.length; ++i) {
                            const cell = cells[i]
                            if (cell === '0') continue
                            const x = inset + (i % size) * pitch
                            const y = inset + Math.floor(i / size) * pitch
                            const white = cell === '2' || cell === '4'
                            g.fillStyle = 'black'
                            disk(x, y, radius)
                            if (white) {
                                g.fillStyle = 'white'
                                disk(x, y, radius - 1.2)
                            }
                            if (cell === '3' || cell === '4') {
                                g.fillStyle = white ? 'black' : 'white'
                                disk(x, y, 0.19 * pitch)
                            }
                        }
                    }
                }
            }
            Rectangle {
                visible: games.live && !!entry.row.canOpen; anchors.right: parent.right; y: 32; height: 108; width: 224
                border.width: entry.enabled ? 4 : 1; color: tap.pressed ? 'black' : 'white'
                Text {
                    anchors.centerIn: parent; font.pixelSize: 38; font.bold: entry.enabled
                    color: tap.pressed ? 'white' : 'black'; text: 'Resume'
                }
            }
            MouseArea {
                id: tap
                anchors.fill: parent
                property double pressedId
                property int pressedSlot
                onPressed: { pressedId = entry.row.id; pressedSlot = entry.slot }
                onClicked: {
                    // Reorder can move the pressed delegate and put another game under the finger.
                    if (pressedId === entry.row.id && pressedSlot === entry.slot)
                        games.action({action:'open', id:pressedId})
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
        readonly property list<int> preset: ({9: [3, 30, 5], 13: [5, 30, 10], 19: [10, 60, 20]})[size]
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
