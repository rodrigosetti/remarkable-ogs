pragma Strict
pragma ComponentBehavior: Bound
import QtQuick

Rectangle {
    id: stone
    property int side: 0
    property bool last: false
    property int mark: 0
    readonly property bool dead: mark === 3
    readonly property bool territory: mark === 1 || mark === 2
    property bool tentative: false
    width: 68; height: width; radius: width / 2
    visible: side !== 0 || mark !== 0
    color: side === 1 ? 'black' : side === 2 ? 'white' : 'transparent'
    border.width: side === 2 ? 4 : 0
    Rectangle {
        anchors.centerIn: parent
        visible: (stone.last || stone.tentative || stone.territory) && !stone.dead
        width: stone.tentative ? 36 : stone.territory ? 28 : 19; height: width
        radius: stone.tentative || stone.territory ? 0 : width / 2
        color: stone.tentative ? 'transparent' : stone.mark === 2 ? 'white' : border.color
        border.color: stone.side === 1 ? 'white' : 'black'
        border.width: stone.tentative || stone.territory ? 5 : 0
    }
    Repeater {
        model: stone.dead ? 2 : 0
        Rectangle {
            required property int index
            anchors.centerIn: parent
            width: 7; height: 47; rotation: index === 0 ? 45 : -45
            color: stone.side === 1 ? 'white' : 'black'
        }
    }
}
