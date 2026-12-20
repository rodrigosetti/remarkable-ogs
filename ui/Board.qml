import QtQuick

Item {
    id: board
    width: 1404; height: width
    property int paints: 0
    property int changes: 0
    property int preview: -1
    property int side: 1
    property bool playable: false
    property bool scoring: false
    property int last: -1
    property bool counted: false
    signal mark(int point)
    onPlayableChanged: if (!playable) preview = -1

    function at(index) { return stones.itemAt(index).side }
    function put(index, color) {
        const item = stones.itemAt(index)
        if (item.side !== color) { item.side = color; changes++ }
    }
    function sync(cells, point) {
        preview = -1
        for (let i = 0; i < 361; i++) put(i, cells[i])
        last = point
    }
    function delta(items, point) {
        preview = -1
        for (const [i, color] of items) put(i, color)
        last = point
    }
    function showScore(score) {
        if (!score && !counted) return
        counted = !!score
        for (let i = 0; i < 361; i++) {
            const item = stones.itemAt(i)
            const mark = score ? score.markers[i] : 0
            if (item.mark !== mark) item.mark = mark
        }
    }
    function hit(px, py) {
        const col = Math.round((px - 54) / 72), row = Math.round((py - 54) / 72)
        if (col < 0 || row < 0 || col > 18 || row > 18) return -1
        return col + 19 * row
    }
    Canvas {
        anchors.fill: parent
        onPaint: {
            board.paints++
            const g = getContext('2d')
            g.fillStyle = 'white'; g.fillRect(0, 0, width, height)
            g.fillStyle = 'black'
            for (let n = 0; n < 19; n++) {
                const edge = n === 0 || n === 18
                const line = edge ? 6 : 3
                const p = 54 + 72 * n - Math.floor(line / 2)
                g.fillRect(p, 51, line, 1302)
                g.fillRect(51, p, 1302, line)
            }
            for (let y = 3; y <= 15; y += 6) {
                for (let x = 3; x <= 15; x += 6) {
                    g.beginPath(); g.arc(54 + x * 72, 54 + y * 72, 10, 0, Math.PI * 2); g.fill()
                }
            }
        }
    }
    Repeater {
        id: stones
        model: 361
        Stone {
            required property int index
            x: 20 + index % 19 * 72; y: 20 + Math.floor(index / 19) * 72
            last: !board.counted && index === board.last
        }
    }
    Stone {
        tentative: true
        side: board.preview < 0 ? 0 : board.side
        x: 20 + board.preview % 19 * 72; y: 20 + Math.floor(board.preview / 19) * 72
    }
    MouseArea {
        anchors.fill: parent
        enabled: board.playable || board.scoring
        preventStealing: true
        function adjust(mouse) {
            const p = board.hit(mouse.x, mouse.y)
            board.preview = board.playable && p >= 0 && board.at(p) === 0 ? p : -1
        }
        onPressed: mouse => adjust(mouse)
        onPositionChanged: mouse => { if (pressed) adjust(mouse) }
        onReleased: mouse => {
            adjust(mouse)
            const point = board.hit(mouse.x, mouse.y)
            if (board.scoring && point >= 0) board.mark(point)
        }
        onCanceled: board.preview = -1
    }
}
