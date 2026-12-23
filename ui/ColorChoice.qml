pragma Strict
import QtQuick

Row {
    id: choice
    property int side: 1
    spacing: 24
    Column {
        width: 524; spacing: 10; anchors.verticalCenter: parent.verticalCenter
        Text { text: 'Your color'; font.pixelSize: 42; font.bold: true }
        Text { text: 'Black moves first.'; font.pixelSize: 35 }
    }
    Action {
        objectName: 'chooseBlack'; width: 272; height: 128; label: 'Black'
        primary: choice.side === 1; onClicked: choice.side = 1
    }
    Action {
        objectName: 'chooseWhite'; width: 272; height: 128; label: 'White'
        primary: choice.side === 2; onClicked: choice.side = 2
    }
}
