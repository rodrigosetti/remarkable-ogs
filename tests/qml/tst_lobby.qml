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
        function init(): void { requests.clear() }

        function actionNamed(container: Item, label: string): Action {
            for (let i = 0; i < container.children.length; ++i) {
                const child = container.children[i]
                const action = child as Action
                if (action && action.label === label) return action
                const match = actionNamed(child, label)
                if (match) return match
            }
            return null
        }

        function sizeButton(selector: BoardSizeSelector, label: string): Action {
            const button = actionNamed(selector, label)
            if (!button) fail('No size button labelled ' + label)
            return button
        }

        function test_savedAccountSignIn(): void {
            const launch = {screen:'signin',local:false,online:false,connection:'',note:'',busy:false,phone:true,saved:true}
            lobby.session = launch
            waitForRendering(lobby)
            const signIn = findChild(lobby, 'signIn')
            compare(signIn.label, 'Sign in with saved account')
            lobby.session = Object.assign({}, launch, {savedName:'Alice'})
            compare(signIn.label, 'Sign in as Alice')
            mouseClick(signIn)
            compare(requests.signalArguments[0][0], {action:'login'})
            lobby.session = Object.assign({}, launch, {saved:false, note:'Saved account removed from this device.'})
            compare(signIn.label, 'Pair with phone')
        }

        function test_settingsFromMainLobbyWithSavedAccount(): void {
            const launch = {screen:'signin',local:false,online:false,phone:true,saved:true,
                            savedName:'Alice',busy:false,note:'Could not sign in. '.repeat(30)}
            lobby.session = launch
            verify(waitForRendering(lobby))
            const settings = findChild(lobby, 'openSettings')
            const bottom = settings.mapToItem(lobby, settings.width, settings.height)
            verify(bottom.x <= lobby.width && bottom.y <= lobby.height)
            mouseClick(settings)
            compare(requests.count, 1)
            compare(requests.signalArguments[0][0], {action:'settings'})
            lobby.session = Object.assign({}, launch, {screen:'settings',preferences:{},note:''})
            verify(waitForRendering(lobby))
            verify(!settings.visible && !findChild(lobby, 'signIn').visible)
            mouseClick(findChild(lobby, 'settingsBack'))
            compare(requests.count, 2)
            compare(requests.signalArguments[1][0], {action:'backfromsettings'})
        }

        function test_offlineLevelLimitsAndRetry(): void {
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
            const small = sizeButton(selector, '9×9')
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

        function test_remoteKeyboardDismissal(): void {
            const options = {opponent:'katago',rank:-10,year:1970,color:1,variety:'normal',resign:true}
            lobby.session = {screen:'remote',local:true,online:false,host:'',port:19190,
                             options:options,size:19,note:'',busy:false}
            verify(waitForRendering(lobby))
            const host = findChild(lobby, 'remoteHost')
            const port = findChild(lobby, 'remotePort')
            const done = actionNamed(lobby, 'Done')
            mouseClick(host)
            for (const digit of '192.168.100.254') keyClick(digit)
            verify(waitForRendering(lobby))
            verify(host.activeFocus && done.visible)
            mouseClick(done)
            verify(!host.activeFocus && !done.visible)
            compare(host.text, '192.168.100.254')
            mouseClick(host)
            mouseClick(port)
            verify(port.activeFocus && done.visible)
            keyClick(Qt.Key_End)
            keyClick(Qt.Key_Backspace)
            keyClick(Qt.Key_1)
            keyClick(Qt.Key_Return)
            verify(!port.activeFocus && !done.visible)
            compare(port.text, '19191')
            mouseClick(host)
            mouseClick(lobby, 60, 120)
            verify(!host.activeFocus && !done.visible)
            mouseClick(port)
            const white = actionNamed(lobby, 'White')
            mouseClick(white)
            verify(white.primary)
            verify(!port.activeFocus && !done.visible)
            compare(requests.count, 0)
            mouseClick(findChild(lobby, 'startRemote'))
            compare(requests.signalArguments[0][0],
                    {action:'startremote',host:'192.168.100.254',port:19191,size:19,
                     options:Object.assign({}, options, {color:2})})
            lobby.session = saved
        }

        function test_remoteRetryPreservesSettingsAndFitsTablet(): void {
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
            const small = sizeButton(selector, '9×9')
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
            mouseClick(sizeButton(selector, '19×19'))
            mouseClick(start)
            compare(requests.signalArguments[2][0].size, 19)

            // Qt 6.4 does not reliably convert nested modelData arrays to typed lists.
            for (const label of ['Classical human', 'White', 'High', 'No']) {
                const button = actionNamed(lobby, label)
                verify(button && button.visible, label)
                mouseClick(button)
                verify(button.primary, label)
            }
            mouseClick(start)
            compare(requests.signalArguments[3][0].options,
                    {opponent:'classical',rank:9,year:1970,color:2,variety:'high',resign:false})
        }

        readonly property var saved: ({screen:'lobby',local:false,online:true,user:'Test',connection:'Connected',
                                        note:'',busy:false,size:13,roster:{count:0,attention:0,rows:[],state:'empty',
                                        liveCount:0,page:0,pages:0,refreshing:false}})

        function enterLive(count: int): void {
            lobby.session = Object.assign({}, saved, {roster:Object.assign({}, saved.roster, {liveCount:count})})
            waitForRendering(lobby)
            const live = findChild(lobby, 'playLive')
            compare(live.label, count ? 'Resume live game' : 'Play live')
            mouseClick(live)
            compare(requests.count, 1)
            compare(requests.signalArguments[0][0], {action:'live'})
            requests.clear()
        }

        function test_backToMainLobby(): void {
            lobby.session = saved
            waitForRendering(lobby)
            const back = findChild(lobby, 'ogsBack')
            verify(back.visible && back.enabled)
            mouseClick(back)
            compare(requests.signalArguments[0][0], {action:'home'})
            lobby.session = Object.assign({}, saved, {busy:true})
            verify(!back.enabled)
            lobby.session = Object.assign({}, saved, {online:false})
            verify(back.enabled)
            for (const screen of ['signin', 'queue']) {
                lobby.session = Object.assign({}, saved, {screen:screen})
                tryVerify(() => !findChild(lobby, 'ogsBack'))
            }
            lobby.session = Object.assign({}, saved, {local:true})
            tryVerify(() => !findChild(lobby, 'ogsBack'))
        }

        function test_browse_data(): var { return [{tag:'Live', live:true}, {tag:'Correspondence', live:false}] }

        function test_browse(data: var): void {
            if (data.live)
                enterLive(2)
            else
                lobby.session = saved
            const first = {id:51, opponent:'First opponent', width:9, height:9, mine:1, moveNo:20,
                           action:'move', canOpen:true, ranked:true, deadlineMs:Date.now() + 9000000}
            const second = Object.assign({}, first, {id:85, opponent:'Long name '.repeat(20), mine:2, action:'score'})
            const rows = [first, second]
            const pageSize = data.live ? 8 : 7
            for (let n = 2; n < pageSize; ++n)
                rows.push(Object.assign({}, first, {id:n, action:null, canOpen:data.live, needsOgs:'Team game'}))
            function show(state, pageRows, page) {
                const roster = Object.assign({}, saved.roster, {state:state, rows:pageRows, attention:2,
                    count:pageRows.length ? 10 : 0, pages:pageRows.length ? 2 : 0, page:page, refreshing:state === 'loading'})
                lobby.session = Object.assign({}, saved, {screen:data.live ? 'live' : 'lobby', roster:roster})
            }
            show('loading', [], 0)
            waitForRendering(lobby)
            const refresh = findChild(lobby, 'refresh')
            verify(!refresh.enabled)
            show('error', [], 0)
            compare(refresh.label, 'Retry')
            mouseClick(refresh)
            compare(requests.signalArguments[0][0], {action:'refresh'})
            show('stale', rows, 0)
            verify(findChild(lobby, 'gamesStatus').text.includes('out of date'))
            show('ready', rows, 0)
            waitForRendering(lobby)
            verify(!findChild(lobby, 'findRated').visible)
            const last = findChild(lobby, 'gameRow' + (pageSize - 1))
            const next = findChild(lobby, 'nextPage')
            verify(last.mapToItem(lobby, 0, last.height).y <= next.mapToItem(lobby, 0, 0).y)
            verify(next.mapToItem(lobby, next.width, next.height).y <= lobby.height)
            if (!data.live) {
                verify(!last.enabled)
                mouseClick(last)
            }
            const top = findChild(lobby, 'gameRow0')
            const target = top.mapToItem(lobby, top.width - 100, top.height / 2)
            mousePress(lobby, target.x, target.y)
            show('ready', [second,first].concat(rows.slice(2)), 0)
            mouseRelease(lobby, target.x, target.y)
            compare(requests.count, 1)
            waitForRendering(lobby)
            mouseClick(lobby, target.x, target.y)
            compare(requests.signalArguments[1][0], {action:'open',id:85})
            mouseClick(next)
            compare(requests.signalArguments[2][0], {action:'page',page:1})
            const headerAction = findChild(lobby, data.live ? 'gamesBack' : 'playLive')
            const headerLocation = headerAction.mapToItem(lobby, 0, 0)
            show('ready', [first,second], 1)
            compare(findChild(lobby, 'refresh'), refresh)
            compare(findChild(lobby, 'nextPage'), next)
            verify(!next.enabled)
            compare(findChild(lobby, data.live ? 'gamesBack' : 'playLive'), headerAction)
            compare(headerAction.mapToItem(lobby, 0, 0), headerLocation)
            mouseClick(findChild(lobby, 'previousPage'))
            compare(requests.signalArguments[3][0], {action:'page',page:0})
            mouseClick(refresh)
            compare(requests.signalArguments[4][0], {action:'refresh'})
            mouseClick(findChild(lobby, data.live ? 'gamesBack' : 'ogsBack'))
            compare(requests.signalArguments[5][0], {action:data.live ? 'lobby' : 'home'})
            compare(requests.count, 6)
        }

        function test_findRated_data(): var {
            return [
                {tag:'9×9', size:9, initial:3, cap:30, main:5},
                {tag:'13×13', size:13, initial:5, cap:30, main:10},
                {tag:'19×19', size:19, initial:10, cap:60, main:20}
            ]
        }

        function test_findRated(row: var): void {
            enterLive(0)
            const live = Object.assign({}, saved, {screen:'live'})
            lobby.session = live
            waitForRendering(lobby)
            const find = findChild(lobby, 'findRated')
            const selector = findChild(lobby, 'matchBoardSize')
            compare(selector.selected, 13)
            compare(requests.count, 0)
            mouseClick(sizeButton(selector, '19×19'))
            mouseClick(sizeButton(selector, row.tag))
            compare(selector.selected, row.size)
            compare(requests.count, 0)
            const terms = findChild(lobby, 'matchTerms')
            verify(terms.text.includes(row.initial + ' min + 10 s per move (' + row.cap + ' min cap)'))
            verify(terms.text.includes(row.main + ' min + 5 × 30 s'))
            compare(find.label, 'Find rated game')
            const bottom = find.mapToItem(lobby, find.width, find.height)
            verify(bottom.x <= lobby.width && bottom.y <= lobby.height)

            lobby.session = Object.assign({}, live, {online:false})
            verify(!find.enabled)
            mouseClick(find)
            lobby.session = Object.assign({}, live, {busy:true})
            verify(!find.enabled)
            mouseClick(find)
            compare(requests.count, 0)

            lobby.session = live
            mouseClick(find)
            compare(requests.count, 1)
            compare(requests.signalArguments[0][0], {action:'find',rated:true,size:row.size})

            lobby.session = Object.assign({}, saved, {screen:'queue', searchSizes:[row.size]})
            tryVerify(() => !findChild(lobby, 'findRated'))
            const cancel = findChild(lobby, 'cancelSearch')
            verify(waitForRendering(cancel))
            mouseClick(cancel)
            compare(requests.count, 2)
            compare(requests.signalArguments[1][0], {action:'cancel'})
        }
    }
}
