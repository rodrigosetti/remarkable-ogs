import QtQuick

Item {
    id: board
    width: 1404; height: width
    property int paints: 0
    property int changes: 0
    property int preview: -1
    property int side: 1
    property bool playable: false
    property bool tapToPlay: false
    readonly property bool hasPreview: !tapToPlay && preview >= 0
    property bool scoring: false
    property var boardToken
    property int last: -1
    property bool counted: false
    property int size: 19
    readonly property real pitch: width / (size + 0.5)
    readonly property real inset: 0.75 * pitch
    signal mark(int point)
    signal play(int point)
    onSizeChanged: grid.requestPaint()
    onPlayableChanged: clearPreview()
    onScoringChanged: clearPreview()
    onTapToPlayChanged: clearPreview()
    onBoardTokenChanged: clearPreview()

    function clearPreview() {
        touch.gestureActive = false
        preview = -1
    }

    function at(index) { return stones.itemAt(index).side }
    function put(index, color) {
        const item = stones.itemAt(index)
        if (item.side !== color) { item.side = color; changes++ }
    }
    function sync(cells, point, size = 19) {
        clearPreview()
        showScore(null)
        board.size = size
        for (let i = 0; i < stones.count; i++) put(i, cells[i])
        last = point
    }
    function delta(items, point) {
        clearPreview()
        for (const [i, color] of items) put(i, color)
        last = point
    }
    function showScore(score) {
        if (!score && !counted) return
        counted = !!score
        for (let i = 0; i < stones.count; i++) {
            const item = stones.itemAt(i)
            const mark = score ? score.markers[i] : 0
            if (item.mark !== mark) item.mark = mark
        }
    }
    function intersection(n) { return inset + pitch * n }
    function hit(px, py) {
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
            const far = last - near
            for (const y of [near, middle, far]) {
                for (const x of [near, middle, far]) {
                    if (board.size !== 19 && (x === middle) !== (y === middle)) continue
                    g.beginPath()
                    g.arc(board.intersection(x), board.intersection(y), 10 * board.pitch / 72, 0, Math.PI * 2)
                    g.fill()
                }
            }
        }
    }
    component PositionedStone: Stone {
        required property int point
        x: board.intersection(point % board.size) - width / 2
        y: board.intersection(Math.floor(point / board.size)) - height / 2
        scale: board.pitch / 72
    }
    Repeater {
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
        function adjust(point) {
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
