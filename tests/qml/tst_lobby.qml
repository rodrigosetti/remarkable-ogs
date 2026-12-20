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
            const saved = {screen:'offline',local:false,online:false,connection:'Offline',note:'',busy:false,level:0}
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
            const start = findChild(lobby, 'startOffline')
            mouseClick(start)
            compare(requests.signalArguments[0][0], {action:'startoffline',level:10,color:2})

            lobby.session = Object.assign({}, saved, {note:'Could not start GNU Go. '.repeat(30)})
            waitForRendering(lobby)
            const error = findChild(lobby, 'offlineError')
            verify(error.visible && error.height > 0)
            verify(error.mapToItem(lobby, error.width, error.height).y <= lobby.height)
            mouseClick(down)
            mouseClick(start)
            compare(requests.signalArguments[1][0], {action:'startoffline',level:9,color:2})
        }

        function test_remoteRetryPreservesSettingsAndFitsTablet() {
            const config = {screen:'remote',local:true,online:false,connection:'Remote engine',
                            host:'192.168.100.254',port:19190,rank:-19,note:'',busy:false}
            lobby.session = config
            waitForRendering(lobby)
            mouseClick(findChild(lobby, 'rankDown'))
            mouseClick(findChild(lobby, 'rankDown'))
            mouseClick(findChild(lobby, 'chooseWhite'))
            const start = findChild(lobby, 'startRemote')
            mouseClick(start)
            compare(requests.signalArguments[0][0],
                    {action:'startremote',host:config.host,port:19190,color:2,rank:-20})
            lobby.session = Object.assign({}, config, {busy:true})
            verify(!start.enabled && findChild(lobby, 'remoteBack').enabled)
            lobby.session = Object.assign({}, config, {note:'Could not connect. Check the Mac server, Wi-Fi, address and port.'})
            waitForRendering(lobby)
            const error = findChild(lobby, 'remoteError')
            verify(error.visible && !error.truncated && error.height > 0)
            verify(error.mapToItem(lobby, error.width, error.height).y <= lobby.height)
            mouseClick(start)
            compare(requests.signalArguments[1][0], requests.signalArguments[0][0])
        }

        function test_ratingRequiresTwoDifferentControls() {
            lobby.session = {screen:'lobby',local:false,online:true,user:'Test',connection:'Connected',note:'',busy:false,active:42}
            waitForRendering(lobby)
            const select = findChild(lobby, 'selectRated')
            const confirm = findChild(lobby, 'confirmRated')
            const bottom = confirm.mapToItem(lobby, confirm.width, confirm.height)
            verify(bottom.x <= lobby.width && bottom.y <= lobby.height)
            mouseClick(confirm)
            mouseClick(select)
            mouseClick(select)
            compare(requests.count,0)
            mouseClick(select)
            mouseClick(confirm)
            compare(requests.count,1)
            compare(requests.signalArguments[0][0], {action:'find',rated:true})
            verify(!confirm.enabled)
        }
    }
}
