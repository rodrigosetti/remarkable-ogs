import QtQuick

Rectangle {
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
        visible: (last || tentative || territory) && !dead
        width: tentative ? 36 : territory ? 28 : 19; height: width
        radius: tentative || territory ? 0 : width / 2
        color: tentative ? 'transparent' : parent.mark === 2 ? 'white' : border.color
        border.color: parent.side === 1 ? 'white' : 'black'
        border.width: tentative || territory ? 5 : 0
    }
    Repeater {
        model: dead ? 2 : 0
        Rectangle {
            required property int index
            anchors.centerIn: parent
            width: 7; height: 47; rotation: index === 0 ? 45 : -45
            color: parent.side === 1 ? 'white' : 'black'
        }
    }
}
