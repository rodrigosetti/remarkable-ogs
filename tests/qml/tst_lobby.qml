import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 936
    Lobby {
        id: lobby
        width: 1404; height: 1872; scale: 0.5; transformOrigin: Item.TopLeft
        session: ({screen:'signin',local:false,online:false,user:'',connection:'Starting',note:'',busy:true})
    }
    SignalSpy { id: requests; target: lobby; signalName: 'action' }
    TestCase {
        name: 'Lobby'
        when: windowShown
        function init() { requests.clear() }

        function test_offlineLevelLimitsAndRetry() {
            const saved = {screen:'offline',local:false,online:false,connection:'Offline',note:'',busy:false,level:0,size:19}
            lobby.session = saved
            waitForRendering(lobby)
            const down = findChild(lobby, 'levelDown')
            const up = findChild(lobby, 'levelUp')
            const level = findChild(lobby, 'offlineLevel')
            compare(level.text, '0')
            mouseClick(down)
            compare(level.text, '0')
            for (let i = 0; i < 11; ++i) mouseClick(up)
            compare(level.text, '10')
            mouseClick(findChild(lobby, 'chooseWhite'))
            const selector = findChild(lobby, 'offlineBoardSize')
            const small = selector.children.filter(item => item.label === '9×9')[0]
            mouseClick(small)
            const start = findChild(lobby, 'startOffline')
            mouseClick(start)
            compare(requests.signalArguments[0][0], {action:'startoffline',level:10,color:2,size:9})

            lobby.session = Object.assign({}, saved, {note:'Could not start GNU Go. '.repeat(30)})
            waitForRendering(lobby)
            const error = findChild(lobby, 'offlineError')
            verify(error.visible && error.height > 0)
            verify(error.mapToItem(lobby, error.width, error.height).y <= lobby.height)
            mouseClick(down)
            mouseClick(start)
            compare(requests.signalArguments[1][0], {action:'startoffline',level:9,color:2,size:9})
        }

        function test_remoteRetryPreservesSettingsAndFitsTablet() {
            const options = {opponent:'modern',rank:-19,year:1970,color:1,variety:'normal',resign:true}
            const config = {screen:'remote',local:true,online:false,connection:'Remote engine',
                            host:'192.168.100.254',port:19190,options:options,size:13,note:'',busy:false}
            lobby.session = config
            waitForRendering(lobby)
            const down = findChild(lobby, 'rankDown')
            const up = findChild(lobby, 'rankUp')
            const rank = findChild(lobby, 'remoteRank')
            const selector = findChild(lobby, 'remoteBoardSize')
            compare(selector.selected, 13)
            const small = selector.children.filter(item => item.label === '9×9')[0]
            mouseClick(down)
            verify(!down.enabled)
            for (let i = 0; i < 19; ++i) mouseClick(up)
            compare(rank.text, '1k')
            mouseClick(up)
            compare(rank.text, '1d')
            mouseClick(down)
            compare(rank.text, '1k')
            for (let i = 0; i < 9; ++i) mouseClick(up)
            compare(rank.text, '9d')
            verify(!up.enabled)
            mouseClick(small)
            const start = findChild(lobby, 'startRemote')
            mouseClick(start)
            compare(requests.signalArguments[0][0],
                    {action:'startremote',host:config.host,port:19190,size:9,options:Object.assign({}, options, {rank:9})})
            lobby.session = Object.assign({}, config, {busy:true})
            verify(!start.enabled && !selector.enabled && findChild(lobby, 'remoteBack').enabled)
            const note = 'The engine refused a 9×9 board. Choose a supported size or server.'
            lobby.session = Object.assign({}, config, {note:note})
            waitForRendering(lobby)
            const error = findChild(lobby, 'remoteError')
            verify(error.visible && !error.truncated && error.height > 0)
            compare(error.text, note)
            verify(error.mapToItem(lobby, error.width, error.height).y <= lobby.height)
            mouseClick(start)
            compare(requests.signalArguments[1][0], requests.signalArguments[0][0])
            mouseClick(selector.children.filter(item => item.label === '19×19')[0])
            mouseClick(start)
            compare(requests.signalArguments[2][0].size, 19)
        }

        function test_backToMainLobby() {
            const saved = {screen:'lobby',local:false,online:true,user:'Test',connection:'Connected',
                           note:'',busy:false,active:42,activeSize:9,size:13}
            lobby.session = saved
            waitForRendering(lobby)
            const back = findChild(lobby, 'ogsBack')
            const game = findChild(lobby, 'gameId')
            verify(back.visible && back.enabled)
            game.text = '42'
            mouseClick(back)
            compare(requests.signalArguments[0][0], {action:'home'})
            compare(game.text, '')
            lobby.session = Object.assign({}, saved, {busy:true})
            verify(!back.enabled)
            lobby.session = Object.assign({}, saved, {online:false})
            verify(back.enabled)
            for (const screen of ['signin', 'queue']) {
                lobby.session = Object.assign({}, saved, {screen:screen})
                verify(!back.visible)
            }
            lobby.session = Object.assign({}, saved, {local:true})
            verify(!back.visible)
        }

        function test_findRated_data() {
            return [
                {tag:'9×9', size:9, initial:3, cap:30, main:5},
                {tag:'13×13', size:13, initial:5, cap:30, main:10},
                {tag:'19×19', size:19, initial:10, cap:60, main:20}
            ]
        }

        function test_findRated(row) {
            const saved = {screen:'lobby',local:false,online:true,user:'Test',connection:'Connected',note:'',busy:false,
                           active:42,activeSize:9,size:13}
            lobby.session = Object.assign({}, saved, {screen:'signin'})
            lobby.session = saved
            waitForRendering(lobby)
            const find = findChild(lobby, 'findRated')
            const selector = findChild(lobby, 'matchBoardSize')
            compare(selector.selected, 13)
            compare(requests.count, 0)
            mouseClick(selector.children.filter(item => item.label === '19×19')[0])
            mouseClick(selector.children.filter(item => item.label === row.tag)[0])
            compare(selector.selected, row.size)
            compare(requests.count, 0)
            const terms = findChild(lobby, 'matchTerms')
            verify(terms.text.includes(row.initial + ' min + 10 s per move (' + row.cap + ' min cap)'))
            verify(terms.text.includes(row.main + ' min + 5 × 30 s'))
            compare(find.label, 'Find rated game')
            const bottom = find.mapToItem(lobby, find.width, find.height)
            verify(bottom.x <= lobby.width && bottom.y <= lobby.height)

            lobby.session = Object.assign({}, saved, {online:false})
            verify(!find.enabled)
            mouseClick(find)
            lobby.session = Object.assign({}, saved, {busy:true})
            verify(!find.enabled)
            mouseClick(find)
            compare(requests.count, 0)

            lobby.session = saved
            mouseClick(find)
            compare(requests.count, 1)
            compare(requests.signalArguments[0][0], {action:'find',rated:true,size:row.size})

            lobby.session = Object.assign({}, saved, {screen:'queue', searchSizes:[row.size]})
            verify(!find.visible)
            const cancel = findChild(lobby, 'cancelSearch')
            verify(waitForPolish(cancel.parent))
            mouseClick(cancel)
            compare(requests.count, 2)
            compare(requests.signalArguments[1][0], {action:'cancel'})
        }
    }
}
