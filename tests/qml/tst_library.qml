import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 936
    Lobby {
        id: lobby
        width: 1404; height: 1872; scale: 0.5; transformOrigin: Item.TopLeft
        session: ({screen:'signin',local:false,online:false,connection:'',note:'',busy:false})
        visible: !review.visible
    }
    Item {
        width: 1404; height: 1872; scale: 0.5; transformOrigin: Item.TopLeft
        visible: review.visible
        Board { id: board; y: 234; playable: true; tapToPlay: true }
    }
    SignalSpy { id: taps; target: board; signalName: 'play' }
    Review {
        id: review
        grid: board
        width: 1404; height: 1872; scale: 0.5; transformOrigin: Item.TopLeft
        visible: false
        session: ({moveNo:0, turn:1, size:9, result:'B+R', black:'Jun', white:'Lee',
                   review:{total:0, vertex:null}})
    }
    SignalSpy { id: requests; target: lobby; signalName: 'action' }
    SignalSpy { id: steps; target: review; signalName: 'action' }
    TestCase {
        name: 'Library'
        when: windowShown
        function test_browseByStableId(): void {
            mouseClick(findChild(lobby, 'openLibrary'))
            compare(requests.signalArguments[0][0], {action:'library'})
            const rows = []
            for (let i = 0; i < 8; ++i)
                rows.push({id:'ogs-900719925474099' + i, black:'Jun', blackRank:'3d', white:'Lee',
                           date:'2026-04-05', result:'W+2.5', size:9, source:'OGS', selected:false})
            lobby.session = {screen:'library',local:true,online:false,busy:false,note:'',
                             library:{page:0,pages:2,count:10,rows:rows,selecting:false,
                                      selectedCount:0,confirmation:null}}
            verify(waitForRendering(lobby))
            verify(!findChild(lobby, 'signIn').visible)
            const last = findChild(lobby, 'gameRow7')
            const next = findChild(lobby, 'nextPage')
            verify(last.mapToItem(lobby, 0, last.height).y <= next.mapToItem(lobby, 0, 0).y)
            verify(next.mapToItem(lobby, next.width, next.height).y <= 1872)
            mouseClick(last)
            compare(requests.signalArguments[1][0], {action:'review',id:rows[7].id})
            mouseClick(next)
            compare(requests.signalArguments[2][0], {action:'page',page:1})
            mouseClick(findChild(lobby, 'libraryHome'))
            compare(requests.signalArguments[3][0], {action:'home'})
        }
        function test_markers(): void {
            const choices = [{point:0,actual:true,selected:false}, {point:null,selected:true}]
            for (let i = 2; i <= 26; ++i) choices.push({point:i, selected:false})
            review.session = Object.assign({}, review.session, {review:{total:1,choices:choices,marks:{26:'circle'}}})
            review.visible = true
            for (const size of [9, 13, 19]) {
                board.sync(Array(size * size).fill(0), -1, size)
                verify(waitForRendering(review))
                for (const [point, letter] of [[0,'A'],[2,'C'],[25,'Z'],[26,'AA']]) {
                    const marker = findChild(review, 'reviewMarker' + point)
                    compare(marker.text, letter)
                    verify(marker.contentWidth <= marker.width)
                    taps.clear()
                    if (point === 26)
                        mouseClick(marker, marker.width - 1, 1)
                    else
                        mouseClick(marker)
                    compare(taps.signalArguments[0][0], point)
                }
            }
            const pass = findChild(review, 'reviewPass')
            compare(pass.label, 'B: Pass')
            compare(findChild(review, 'review-next').label, 'Next: B')
            steps.clear()
            mouseClick(pass)
            compare(steps.signalArguments[0][0], {action:'trialpass'})
            review.visible = false
        }
        function test_destinations(): void {
            review.visible = true
            verify(waitForRendering(review))
            const stepsBack = ['first','backten','previous']
            const stepsForward = ['next','forwardten','last']
            for (const move of [0, 5, 20]) {
                review.session = Object.assign({}, review.session, {moveNo:move, review:{total:20,vertex:'pass'}})
                for (const step of stepsBack.concat(stepsForward)) {
                    const button = findChild(review, 'review-' + step)
                    const corner = button.mapToItem(review, button.width, button.height)
                    verify(corner.x <= 1404 && corner.y <= 1872)
                    compare(button.enabled, stepsBack.includes(step) ? move > 0 : move < 20)
                    steps.clear()
                    mouseClick(button)
                    compare(steps.count, button.enabled ? 1 : 0)
                    if (button.enabled) compare(steps.signalArguments[0][0], {action:'navigate', step:step})
                }
            }
            steps.clear()
            mouseClick(findChild(review, 'reviewBack'))
            compare(steps.signalArguments[0][0], {action:'backtolibrary'})
            review.visible = false
        }
    }
}
