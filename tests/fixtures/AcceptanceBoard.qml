pragma Strict
import QtQuick
import '../../ui'

// Exercise the real Board without depending on mode-specific snapshot wiring.
Rectangle {
    id: root
    width: 1404; height: 1872
    required property int size
    property int moves: 0
    property bool scoring: false
    readonly property int preview: grid.preview
    readonly property string removed: 'aa' + String.fromCharCode(96 + size) + 'a'
    // Match the JSON status snapshot read by the native acceptance driver.
    readonly property var session: ({ screen: scoring ? 'scoring' : 'play', moveNo: moves,
                                      canAct: true, canPlay: !scoring, remote: true, proposal: removed })
    Board {
        id: grid; objectName: 'board'; y: 234
        size: root.size
        playable: !root.scoring
        side: root.moves % 2 + 1
    }
    Action {
        y: 1752; label: 'Play'; visible: grid.preview >= 0
        onClicked: {
            grid.delta([[grid.preview, grid.side]], grid.preview)
            root.moves++
        }
    }
    Action {
        x: 340; y: 1752; label: 'Score'; visible: !root.scoring
        onClicked: {
            const n = root.size
            const markers = Array(n * n).fill(0)
            markers[0] = markers[n - 1] = 3
            markers[n * (n - 1) + 1] = 1
            markers[n - 2] = 2
            grid.showScore({markers: markers})
            root.scoring = true
        }
    }
    Action { x: 680; y: 1752; label: 'Accept score'; visible: root.scoring; onClicked: enabled = false }
    Text { x: 48; y: 1640; objectName: 'blackTotal'; text: '1'; visible: root.scoring }
    Text { x: 100; y: 1640; objectName: 'whiteTotal'; text: '1'; visible: root.scoring }
}
