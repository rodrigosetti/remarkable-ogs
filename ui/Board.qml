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
    property bool stoneNavigation: false
    readonly property bool hasPreview: !tapToPlay && preview >= 0
    property bool scoring: false
    property bool annotating: false
    property var annotations: null
    property double boardToken: 0
    property int last: -1
    readonly property bool counted: stones.counted
    property int size: 19
    readonly property int coordinateMargin: showCoordinates ? 24 : 0
    readonly property real pitch: (width - coordinateMargin) / (size + 0.5)
    readonly property real inset: coordinateMargin + 0.75 * pitch
    signal mark(int point)
    signal annotate(int point)
    signal play(int point)
    signal stoneTap(int point)
    onPitchChanged: grid.requestPaint()
    onShowCoordinatesChanged: clearPreview()
    onPlayableChanged: clearPreview()
    onScoringChanged: clearPreview()
    onAnnotatingChanged: clearPreview()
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
            // Place the labels against the inner edge of the non-interactive gutter.
            readonly property real labelEdge: board.inset - board.pitch / 2 - 4
            Text {
                text: 'ABCDEFGHJKLMNOPQRST'[coordinates.index]
                font.pixelSize: 34; font.bold: true
                x: coordinates.center - width / 2
                y: coordinates.labelEdge - baselineOffset - 3
            }
            Text {
                text: String(board.size - coordinates.index)
                font.pixelSize: 32; font.bold: true
                x: 3; width: coordinates.labelEdge - x
                horizontalAlignment: Text.AlignRight
                fontSizeMode: Text.HorizontalFit; minimumPixelSize: 28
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
            last: !board.counted && index === board.last && !board.annotations?.[index]
        }
    }
    PositionedStone {
        point: board.preview
        tentative: true
        side: point < 0 ? 0 : board.side
    }
    Loader {
        anchors.fill: parent
        active: board.annotations !== null
        sourceComponent: Canvas {
            id: markings
            onPaint: {
                const g = getContext('2d')
                g.clearRect(0, 0, width, height)
                const marks = board.annotations
                if (!marks) return
                const r = board.pitch * 0.20
                g.lineJoin = 'round'; g.lineCap = 'round'
                const points = Object.keys(marks)
                for (let i = 0; i < points.length; ++i) {
                    const key = points[i]
                    const point = Number(key)
                    const x = board.intersection(point % board.size)
                    const y = board.intersection(Math.floor(point / board.size))
                    g.beginPath()
                    switch (marks[key]) {
                    case 'triangle':
                        g.moveTo(x, y - r * 1.15)
                        g.lineTo(x + r, y + r * 0.72)
                        g.lineTo(x - r, y + r * 0.72)
                        g.closePath()
                        break
                    case 'circle':
                        g.arc(x, y, r, 0, Math.PI * 2)
                        break
                    case 'square':
                        g.rect(x - r, y - r, 2 * r, 2 * r)
                        break
                    case 'cross':
                        g.moveTo(x - r, y - r); g.lineTo(x + r, y + r)
                        g.moveTo(x - r, y + r); g.lineTo(x + r, y - r)
                        break
                    case 'selected':
                        g.moveTo(x, y - r); g.lineTo(x + r, y)
                        g.lineTo(x, y + r); g.lineTo(x - r, y)
                        g.closePath()
                        break
                    }
                    const black = board.at(point) === 1
                    g.strokeStyle = black ? 'black' : 'white'
                    g.lineWidth = board.pitch * 0.115
                    g.stroke()
                    g.strokeStyle = black ? 'white' : 'black'
                    g.lineWidth = board.pitch * 0.063
                    g.stroke()
                }
            }
            Connections {
                target: board
                function onAnnotationsChanged(): void { markings.requestPaint() }
                function onPitchChanged(): void { markings.requestPaint() }
            }
        }
    }
    MouseArea {
        id: touch
        anchors.fill: parent
        enabled: board.playable || board.scoring || board.annotating
        preventStealing: true
        property int cancelPoint: -1
        property bool gestureActive: false
        property int pressedStone: -1
        property point pressPosition

        function trackStoneTap(point: int, x: real, y: real): void {
            if (pressedStone >= 0 && (point !== pressedStone ||
                    Math.abs(x - pressPosition.x) > board.pitch / 4 ||
                    Math.abs(y - pressPosition.y) > board.pitch / 4))
                pressedStone = -1
        }

        function adjust(point: int): void {
            if (point !== cancelPoint) cancelPoint = -1
            board.preview = point >= 0 && board.at(point) === 0 ? point : -1
        }
        onPressed: mouse => {
            gestureActive = true
            pressedStone = -1
            if (board.scoring || board.annotating) return
            const point = board.hit(mouse.x, mouse.y)
            if (board.stoneNavigation && point >= 0 && board.at(point) !== 0) {
                pressedStone = point
                pressPosition = Qt.point(mouse.x, mouse.y)
            }
            cancelPoint = point === board.preview ? point : -1
            adjust(point)
        }
        onPositionChanged: mouse => {
            if (gestureActive && !board.scoring && !board.annotating) {
                const point = board.hit(mouse.x, mouse.y)
                trackStoneTap(point, mouse.x, mouse.y)
                adjust(point)
            }
        }
        onReleased: mouse => {
            if (!gestureActive) return
            gestureActive = false
            const point = board.hit(mouse.x, mouse.y)
            if (board.annotating) {
                if (point >= 0) board.annotate(point)
            } else if (board.scoring) {
                if (point >= 0) board.mark(point)
            } else if (board.tapToPlay) {
                board.preview = -1
                if (point >= 0 && board.at(point) === 0) {
                    board.play(point)
                } else if (board.stoneNavigation) {
                    trackStoneTap(point, mouse.x, mouse.y)
                    if (pressedStone >= 0) board.stoneTap(pressedStone)
                }
            } else if (cancelPoint >= 0 && point === cancelPoint) {
                board.preview = -1
            } else {
                adjust(point)
            }
        }
        onCanceled: board.clearPreview()
    }
}
