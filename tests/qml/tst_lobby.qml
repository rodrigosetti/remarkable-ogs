import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 936
    Lobby {
        id: lobby
        width: 1404; height: 1872; scale: 0.5; transformOrigin: Item.TopLeft
        session: ({screen:'lobby',local:false,online:true,user:'Test',connection:'Connected',note:'',busy:false,active:42})
    }
    SignalSpy { id: requests; target: lobby; signalName: 'action' }
    TestCase {
        name: 'Lobby'
        when: windowShown
        function test_ratingRequiresTwoDifferentControls() {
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
