import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 936
    Games {
        id: games
        width: 1404; height: 1872; scale: 0.5; transformOrigin: Item.TopLeft
        session: ({screen:'lobby',online:true,busy:false,size:19,
                   roster:{state:'empty',rows:[],page:0,pages:1,count:0,attention:0}})
    }
    SignalSpy { id: requests; target: games; signalName: 'action' }
    SignalSpy { id: firstPaint; signalName: 'painted' }
    SignalSpy { id: secondPaint; signalName: 'painted' }

    TestCase {
        name: 'Games'
        when: windowShown

        function row(id: int, size: int, preview: var): var {
            return {id:id, opponent:'Opponent ' + id, opponentRank:'10k', mine:1, action:'move',
                    width:size, height:size, canOpen:true, moveNo:21, ranked:true, preview:preview}
        }
        function cells(size: int, start: string): string { return start.padEnd(size * size, '0') }
        function publish(rows: var, page: int, screen: string): void {
            // Reparse every row as it arrives via the page IPC.
            games.session = JSON.parse(JSON.stringify({screen:screen,online:true,busy:false,size:19,
                roster:{state:rows.length ? 'ready' : 'empty',rows:rows,page:page,pages:2,
                        count:10,attention:2,refreshing:false}}))
        }
        function entry(slot: int): Item { return findChild(games, 'gameRow' + slot) }
        function board(slot: int): Canvas { return findChild(entry(slot), 'gamePreview') }
        function paintFrame(): void { grabImage(games.parent) }

        function init(): void {
            firstPaint.target = null
            secondPaint.target = null
            firstPaint.clear()
            secondPaint.clear()
            requests.clear()
            publish([], 0, 'lobby')
            tryVerify(() => !entry(0))
        }

        function test_refreshClockAndReorder(): void {
            const first = row(51, 9, cells(9, '302'))
            const second = row(85, 13, cells(13, '104'))
            first.deadlineMs = Date.now() + 30 * 60000 + 30000
            publish([first, second], 0, 'lobby')
            const small = board(0), medium = board(1)
            verify(small && medium)
            firstPaint.target = small
            secondPaint.target = medium
            tryVerify(() => firstPaint.count > 0 && secondPaint.count > 0)
            paintFrame()
            const smallBase = firstPaint.count, mediumBase = secondPaint.count
            const timing = findChild(entry(0), 'gameTiming')
            compare(timing.text, '30 min')

            second.opponent = 'Renamed opponent'
            publish([first, second], 0, 'lobby')
            games.now += 60000
            compare(timing.text, '29 min')
            paintFrame()
            compare(board(0), small)
            compare(board(1), medium)
            compare(firstPaint.count, smallBase)
            compare(secondPaint.count, mediumBase)

            second.preview = cells(13, '102') // A pass clears the last-stone marker.
            ++second.moveNo
            publish([first, second], 0, 'lobby')
            tryCompare(secondPaint, 'count', mediumBase + 1)
            paintFrame()
            compare(board(1), medium)
            compare(firstPaint.count, smallBase)

            const target = small.mapToItem(games, 72, 72)
            mousePress(games, target.x, target.y)
            publish([second, first], 0, 'lobby')
            mouseRelease(games, target.x, target.y)
            paintFrame()
            compare(requests.count, 0)
            compare(board(0), medium)
            compare(board(1), small)
            compare(firstPaint.count, smallBase)
            compare(secondPaint.count, mediumBase + 1)
            mouseClick(games, target.x, target.y)
            compare(requests.count, 1)
            compare(requests.signalArguments[0][0], {action:'open',id:85})
        }

        function test_paginationSparseAndLive(): void {
            const first = row(51, 9, cells(9, '3'))
            const unsupported = Object.assign(row(66, 13, null), {canOpen:false,needsOgs:'Team game'})
            const large = row(85, 19, cells(19, '04'))
            publish([first, unsupported], 0, 'lobby')
            verify(board(0))
            verify(!board(1))
            compare(findChild(entry(1), 'gameTiming').text, 'Team game · Use OGS')
            mouseClick(findChild(games, 'nextPage'))
            compare(requests.signalArguments[0][0], {action:'page',page:1})

            publish([large], 1, 'lobby')
            tryVerify(() => !entry(1) && board(0) && board(0).cells === large.preview)
            const sparse = Object.assign({}, large, {preview:null,moveNo:22})
            publish([sparse], 1, 'lobby')
            tryVerify(() => !board(0))
            mouseClick(entry(0))
            compare(requests.signalArguments[1][0], {action:'open',id:85})

            large.preview = cells(19, '0123')
            publish([large], 1, 'lobby')
            tryVerify(() => board(0) && board(0).cells === large.preview)
            mouseClick(findChild(games, 'previousPage'))
            compare(requests.signalArguments[2][0], {action:'page',page:0})
            publish([first], 0, 'lobby')
            tryVerify(() => board(0) && board(0).cells === first.preview)

            publish([first], 0, 'live')
            tryVerify(() => !board(0))
            mouseClick(entry(0), entry(0).width - 100, entry(0).height / 2)
            compare(requests.signalArguments[3][0], {action:'open',id:51})
        }
    }
}
