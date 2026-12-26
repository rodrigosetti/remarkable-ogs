pragma Strict
pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: board
    width: 1404; height: width
    property int paints: 0
    readonly property int changes: stones.changes
    property int preview: -1
    property int side: 1
    property bool playable: false
    property bool tapToPlay: false
    property bool showCoordinates: false
    readonly property bool hasPreview: !tapToPlay && preview >= 0
    property bool scoring: false
    property double boardToken: 0
    property int last: -1
    readonly property bool counted: stones.counted
    property int size: 19
    readonly property int coordinateMargin: showCoordinates ? 24 : 0
    readonly property real pitch: (width - coordinateMargin) / (size + 0.5)
    readonly property real inset: coordinateMargin + 0.75 * pitch
    signal mark(int point)
    signal play(int point)
    onSizeChanged: grid.requestPaint()
    onShowCoordinatesChanged: {
        clearPreview()
        grid.requestPaint()
    }
    onPlayableChanged: clearPreview()
    onScoringChanged: clearPreview()
    onTapToPlayChanged: clearPreview()
    onBoardTokenChanged: clearPreview()

    function clearPreview(): void {
        touch.gestureActive = false
        preview = -1
    }

    function at(index: int): int { return stones.at(index) }
    // Board snapshots, [point, color] deltas and score markers are JSON arrays.
    function sync(cells: var, point: int, size: int): void {
        clearPreview()
        showScore(null)
        // Older snapshots omit size; an omitted int is coerced to 0 on newer Qt.
        board.size = size || 19
        stones.sync(cells)
        last = point
    }
    function delta(items: var, point: int): void {
        clearPreview()
        stones.delta(items)
        last = point
    }
    function showScore(score: var): void { stones.showScore(score) }
    function intersection(n: int): real { return inset + pitch * n }
    function hit(px: real, py: real): int {
        const col = Math.round((px - inset) / pitch), row = Math.round((py - inset) / pitch)
        if (col < 0 || row < 0 || col >= size || row >= size) return -1
        return col + size * row
    }
    Canvas {
        id: grid
        anchors.fill: parent
        onPaint: {
            board.paints++
            const g = getContext('2d')
            g.fillStyle = 'white'; g.fillRect(0, 0, width, height)
            g.fillStyle = 'black'
            const last = board.size - 1
            const start = board.inset - 3
            const length = last * board.pitch + 6
            for (let n = 0; n <= last; n++) {
                const line = n === 0 || n === last ? 6 : 3
                const p = board.intersection(n) - Math.floor(line / 2)
                g.fillRect(p, start, line, length)
                g.fillRect(start, p, length, line)
            }
            const near = board.size === 9 ? 2 : 3
            const middle = last / 2
            const stars = [near, middle, last - near]
            for (let row = 0; row < stars.length; ++row) {
                const y = stars[row]
                for (let col = 0; col < stars.length; ++col) {
                    const x = stars[col]
                    if (board.size !== 19 && (x === middle) !== (y === middle)) continue
                    g.beginPath()
                    g.arc(board.intersection(x), board.intersection(y), 10 * board.pitch / 72, 0, Math.PI * 2)
                    g.fill()
                }
            }
        }
    }
    Repeater {
        model: board.showCoordinates ? board.size : 0
        Item {
            id: coordinates
            required property int index
            readonly property real center: board.intersection(index)
            // An edge point's touch target starts half a pitch before its center.
            readonly property real gutterCenter: (board.inset - board.pitch / 2) / 2
            Text {
                text: 'ABCDEFGHJKLMNOPQRST'[coordinates.index]
                font.pixelSize: 26; font.bold: true
                x: coordinates.center - width / 2
                y: coordinates.gutterCenter - height / 2
            }
            Text {
                text: String(board.size - coordinates.index)
                font.pixelSize: 26; font.bold: true
                x: coordinates.gutterCenter - width / 2
                y: coordinates.center - height / 2
            }
        }
    }
    component PositionedStone: Stone {
        required property int point
        x: board.intersection(point % board.size) - width / 2
        y: board.intersection(Math.floor(point / board.size)) - height / 2
        scale: board.pitch / 72
    }
    Stones {
        id: stones
        model: board.size * board.size
        PositionedStone {
            required property int index
            point: index
            last: !board.counted && index === board.last
        }
    }
    PositionedStone {
        point: board.preview
        tentative: true
        side: point < 0 ? 0 : board.side
    }
    MouseArea {
        id: touch
        anchors.fill: parent
        enabled: board.playable || board.scoring
        preventStealing: true
        property int cancelPoint: -1
        property bool gestureActive: false
        function adjust(point: int): void {
            if (point !== cancelPoint) cancelPoint = -1
            board.preview = point >= 0 && board.at(point) === 0 ? point : -1
        }
        onPressed: mouse => {
            gestureActive = true
            if (board.scoring) return
            const point = board.hit(mouse.x, mouse.y)
            cancelPoint = point === board.preview ? point : -1
            adjust(point)
        }
        onPositionChanged: mouse => {
            if (gestureActive && !board.scoring) adjust(board.hit(mouse.x, mouse.y))
        }
        onReleased: mouse => {
            if (!gestureActive) return
            gestureActive = false
            const point = board.hit(mouse.x, mouse.y)
            if (board.scoring) {
                if (point >= 0) board.mark(point)
            } else if (board.tapToPlay) {
                board.preview = -1
                if (point >= 0 && board.at(point) === 0) board.play(point)
            } else if (cancelPoint >= 0 && point === cancelPoint) {
                board.preview = -1
            } else {
                adjust(point)
            }
        }
        onCanceled: board.clearPreview()
    }
}
