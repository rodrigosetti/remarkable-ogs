import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 758
    Item {
        id: surface
        width: 702; height: 702
        Board { id: board; transformOrigin: Item.TopLeft; scale: 0.5 }
    }
    PlayerClock {
        id: clock
        y: 702; scale: 0.5; transformOrigin: Item.TopLeft
        side: 1; clock: ({text:'10:00',periods:0,overtime:false})
    }
    SignalSpy { id: marks; target: board; signalName: 'mark' }
    SignalSpy { id: plays; target: board; signalName: 'play' }
    TestCase {
        name: 'Board'
        when: windowShown

        // Physical coordinates on the half-scale surface, independent of Board.hit().
        function pitch(size: int): real { return (board.showCoordinates ? 690 : 702) / (size + 0.5) }
        function pixel(size: int, n: real): int {
            return Math.round((board.showCoordinates ? 12 : 0) + pitch(size) * (0.75 + n))
        }
        function red(image: var, size: int, col: int, row: int, dx: int, dy: int): int {
            return image.red(pixel(size, col) + dx, pixel(size, row) + dy)
        }
        function empty(size: int): var { return Array(size * size).fill(0) }
        function points(size: int): var {
            const end = size - 1, mid = end / 2
            return [[0,0], [end,0], [0,end], [end,end], [mid,0], [end,mid], [mid,end], [0,mid], [mid,mid]]
        }
        function reset(size: int, coordinates: bool): void {
            board.showCoordinates = coordinates
            board.tapToPlay = false
            board.playable = true
            board.scoring = false
            board.showScore(null)
            board.sync(empty(size), -1, size)
            marks.clear()
            plays.clear()
        }
        function test_gestures_data(): var {
            const rows = []
            for (const size of [9, 13, 19])
                for (const coordinates of [false, true])
                    rows.push({tag: `${size}-coordinates-${coordinates}`, size, coordinates})
            return rows
        }
        function test_gestures(data: var): void {
            const size = data.size
            reset(size, !!data.coordinates)
            const end = size - 1, mid = end / 2
            for (const [col, row] of points(size)) {
                // Aim away from the exact intersection, but inside its target.
                const dx = col === end ? -0.2 : 0.2, dy = row === end ? -0.2 : 0.2
                mouseClick(surface, pixel(size, col + dx), pixel(size, row + dy))
                compare(board.preview, row * size + col)
            }
            const offset = Math.round(pitch(size) * 0.13)
            compare(red(grabImage(surface), size, mid, mid, offset, offset), 0)
            mousePress(surface, pixel(size, 0), pixel(size, 0))
            mouseMove(surface, pixel(size, end), pixel(size, mid))
            compare(board.preview, mid * size + end)
            mouseRelease(surface, 1, pixel(size, mid))
            compare(board.preview, -1)
            compare(red(grabImage(surface), size, mid, mid, offset, offset), 255)

            const occupied = mid * size + end
            board.delta([[occupied, 2]], occupied)
            mouseClick(surface, pixel(size, end), pixel(size, mid))
            compare(board.preview, -1)
            compare(marks.count, 0)
            board.playable = false
            board.scoring = true
            for (const [col, row] of points(size)) {
                mouseClick(surface, pixel(size, col), pixel(size, row))
                compare(marks.signalArguments[marks.count - 1][0], row * size + col)
                compare(board.preview, -1)
            }
            mouseClick(surface, pixel(size, mid), pixel(size, mid))
            compare(marks.signalArguments[9][0], mid * size + mid)
            for (const [x, y] of [[1, pixel(size, mid)], [pixel(size, mid), 1]]) {
                mouseClick(surface, x, y)
                mousePress(surface, pixel(size, 0), pixel(size, 0))
                mouseRelease(surface, x, y)
            }
            compare(marks.count, 10)
            compare(plays.count, 0)
        }
        function test_repeatTapAndDrag_data(): var { return test_gestures_data() }
        function test_repeatTapAndDrag(data: var): void {
            const size = data.size
            reset(size, !!data.coordinates)
            const mid = (size - 1) / 2
            const x = pixel(size, mid), y = pixel(size, mid)
            const nextX = pixel(size, mid + 1), otherX = pixel(size, mid - 1)
            const point = mid * size + mid
            board.delta([[0, 2]], 0)
            const changes = board.changes, side = board.side

            mouseClick(surface, x, y)
            compare(board.preview, point)
            mouseClick(surface, pixel(size, mid + 0.2), y)
            compare(board.preview, -1)
            compare(board.changes, changes)
            compare(board.last, 0)
            compare(board.side, side)
            compare(marks.count, 0)
            mouseClick(surface, x, y)
            compare(board.preview, point)

            mousePress(surface, x, y)
            mouseMove(surface, nextX, y)
            compare(board.preview, point + 1)
            mouseRelease(surface, nextX, y)
            compare(board.preview, point + 1)

            mousePress(surface, nextX, y)
            mouseMove(surface, x, y)
            mouseMove(surface, nextX, y)
            mouseRelease(surface, nextX, y)
            compare(board.preview, point + 1)

            mouseClick(surface, otherX, y)
            compare(board.preview, point - 1)
        }
        function test_tapToPlay_data(): var { return test_gestures_data() }
        function test_tapToPlay(data: var): void {
            const size = data.size
            reset(size, !!data.coordinates)
            board.tapToPlay = true
            const x = pixel(size, 1), y = pixel(size, 1), next = pixel(size, 2)
            const touch = touchEvent(surface)
            touch.press(0, surface, x, y).commit()
            tryCompare(board, 'preview', size + 1)
            compare(plays.count, 0)
            touch.move(0, surface, next, y).commit()
            tryCompare(board, 'preview', size + 2)
            compare(plays.count, 0)
            touch.release(0, surface, next, y).commit()
            tryCompare(plays, 'count', 1)
            compare(plays.signalArguments[0][0], size + 2)
            compare(board.preview, -1)

            mousePress(surface, x, y)
            mouseMove(surface, 1, y)
            mouseRelease(surface, 1, y)
            compare(board.preview, -1)
            board.delta([[size + 2, 2]], size + 2)
            mousePress(surface, x, y)
            mouseRelease(surface, next, y)
            compare(board.preview, -1)
            board.playable = false
            board.scoring = true
            mouseClick(surface, next, y)
            compare(marks.count, 1)
            compare(marks.signalArguments[0][0], size + 2)
            compare(plays.count, 1)
        }
        function test_coordinateGutters_data(): var { return test_gestures_data() }
        function test_coordinateGutters(data: var): void {
            const size = data.size
            reset(size, data.coordinates)
            const edge = Math.floor(pixel(size, -0.5)) - 1
            const image = grabImage(surface)
            for (let i = 0; i < size; i++) {
                const center = pixel(size, i)
                let top = -1, left = -1
                // The strips are outside the hit region, and the windows are centered on each intersection.
                for (let d = -12; d <= 12; d++)
                    for (let n = 0; n < edge; n++) {
                        if (image.red(center + d, n) < 128) top = Math.max(top, n)
                        if (image.red(n, center + d) < 128) left = Math.max(left, n)
                        compare(image.red(center + d, 701 - n), 255)
                        compare(image.red(701 - n, center + d), 255)
                    }
                if (data.coordinates) {
                    verify(top >= edge - 6, 'Letter sits near the inner edge of the gutter')
                    verify(left >= edge - 6, 'Number sits near the inner edge of the gutter')
                } else {
                    compare(top, -1)
                    compare(left, -1)
                }
            }
            const center = pixel(size, 0), label = edge - 4
            for (const mode of ['preview', 'tap', 'scoring']) {
                board.tapToPlay = mode === 'tap'
                board.playable = mode !== 'scoring'
                board.scoring = mode === 'scoring'
                for (const [x, y] of [[center, label], [label, center]]) {
                    mouseClick(surface, x, y)
                    compare(board.preview, -1)
                    mousePress(surface, center, center)
                    mouseMove(surface, x, y)
                    mouseRelease(surface, x, y)
                    compare(board.preview, -1)
                }
                compare(marks.count, 0)
                compare(plays.count, 0)
            }
        }
        function test_invalidatedGesture_data(): var {
            const rows = []
            for (const size of [9, 13, 19])
                for (const mode of ['preview', 'tap', 'scoring'])
                    for (const change of ['sync', 'delta', 'cancel', 'token', 'tapMode', 'scoringMode', 'lock', 'coordinates'])
                        rows.push({tag: `${size}-${mode}-${change}`, size, mode, change})
            return rows
        }
        function test_invalidatedGesture(data: var): void {
            const size = data.size
            reset(size, !!data.coordinates)
            board.tapToPlay = data.mode === 'tap'
            board.scoring = data.mode === 'scoring'
            board.playable = !board.scoring
            const x = pixel(size, 1), y = pixel(size, 1), next = pixel(size, 2)
            const target = size + 2

            mousePress(surface, x, y)
            switch (data.change) {
            case 'sync':
                const cells = empty(size)
                cells[0] = 1
                board.sync(cells, 0, size)
                break
            case 'delta': board.delta([[0, 1]], 0); break
            case 'cancel': board.clearPreview(); break
            case 'token': board.boardToken++; break
            case 'tapMode': board.tapToPlay = !board.tapToPlay; break
            case 'coordinates': board.showCoordinates = true; break
            case 'scoringMode':
                // Keep the MouseArea enabled across the mode change.
                if (board.scoring) {
                    board.playable = true
                    board.scoring = false
                } else {
                    board.scoring = true
                    board.playable = false
                }
                break
            case 'lock':
                if (board.scoring) {
                    board.scoring = false
                    board.scoring = true
                } else {
                    board.playable = false
                    board.playable = true
                }
                break
            }
            const afterChange = board.preview
            mouseMove(surface, next, y)
            const afterDrag = board.preview
            mouseRelease(surface, next, y)
            compare(afterChange, -1, 'Change clears the candidate')
            compare(afterDrag, -1, 'Held drag cannot recreate the candidate')
            compare(board.preview, -1, 'Held release cannot leave a preview')
            compare(plays.count, 0, 'Held release cannot play')
            compare(marks.count, 0, 'Held release cannot mark')

            mouseClick(surface, pixel(size, 2), pixel(size, 1))
            if (board.scoring) {
                compare(marks.count, 1)
                compare(marks.signalArguments[0][0], target)
                compare(plays.count, 0)
                compare(board.preview, -1)
            } else if (board.tapToPlay) {
                compare(plays.count, 1)
                compare(plays.signalArguments[0][0], target)
                compare(marks.count, 0)
                compare(board.preview, -1)
            } else {
                compare(board.preview, target)
                compare(plays.count, 0)
                compare(marks.count, 0)
            }
        }
        function test_resizeAndMarks_data(): var {
            return [false, true].map(coordinates => ({tag: `coordinates-${coordinates}`, coordinates}))
        }
        function test_resizeAndMarks(data: var): void {
            reset(19, data.coordinates)
            for (const size of [19, 9, 9, 13, 19]) {
                const end = size - 1, mid = end / 2, star = size === 9 ? 2 : 3
                const dx = Math.round(pitch(size) * 0.17)
                const dot = Math.round(pitch(size) * 0.06)
                const cells = empty(size)
                for (const [col, row] of points(size)) cells[row * size + col] = 1
                cells[end * size + end] = 2
                if (size === 19) board.sync(cells, 0) // Legacy Main.qml caller.
                else board.sync(cells, 0, size)
                compare(board.preview, -1)
                const image = grabImage(surface)
                for (const [col, row] of points(size))
                    compare(red(image, size, col, row, dx, dx), col === end && row === end ? 255 : 0)
                compare(red(image, size, 0, 0, 0, 0), 255) // Last move on black.
                verify(red(image, size, end, end, Math.round(pitch(size) * 0.44), 0) < 128) // White outline.
                compare(red(image, size, star, star, dot, dot), 0)
                compare(red(image, size, mid, star, dot, dot), size === 19 ? 0 : 255)
                compare(red(image, size, star, end, dx, dx), 255) // No previous score marks.
                compare(red(image, size, star, 0, dx, -dx), 255)

                const markers = empty(size)
                markers[0] = 3
                markers[end * size + star] = 1
                markers[star] = 2
                board.showScore({markers: markers})
                const scored = grabImage(surface)
                compare(red(scored, size, 0, 0, dx, dx), 255) // Dead cross.
                compare(red(scored, size, star, end, dot, dot), 0) // Black territory.
                compare(red(scored, size, star, 0, 0, 0), 255) // White territory interior.
                verify(red(scored, size, star, 0, dx, -dx) < 128) // White territory outline.
                mouseClick(surface, pixel(size, star), pixel(size, star))
                compare(board.preview, star * size + star)
            }
        }
        function test_clockTicks(): void {
            reset(19, false)
            tryVerify(() => board.paints > 0)
            grabImage(surface)
            const paints = board.paints, changes = clock.changes
            for (const text of ['09:59', '09:58', '09:57']) {
                clock.clock = {text: text, periods: 0, overtime: false}
                grabImage(surface)
            }
            compare(clock.changes, changes + 3)
            compare(board.paints, paints)
        }
    }
}
