pragma Strict
import QtQuick

Column {
    id: setup
    required property string note
    signal action(var intent)
    property int level
    property int size: 19
    spacing: 36

    Column {
        width: parent.width; spacing: 20
        Text { text: 'Offline game'; font.pixelSize: 60; font.bold: true }
        Text {
            width: parent.width; font.pixelSize: 38; wrapMode: Text.Wrap
            text: 'Chinese rules    /    7.5 komi    /    Untimed'
        }
    }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    BoardSizeSelector {
        objectName: 'offlineBoardSize'
        selected: setup.size
        onChoose: size => setup.size = size
    }
    Row {
        spacing: 24
        Column {
            width: 524; spacing: 10; anchors.verticalCenter: parent.verticalCenter
            Text { text: 'GNU Go level'; font.pixelSize: 42; font.bold: true }
            Text { text: '0 (easiest) to 10 (hardest)'; font.pixelSize: 35 }
        }
        Action {
            objectName: 'levelDown'; width: 164; height: 128; label: '−'
            enabled: setup.level > 0; onClicked: --setup.level
        }
        Text {
            objectName: 'offlineLevel'; width: 192; height: 128
            horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 72; font.bold: true; text: setup.level
        }
        Action {
            objectName: 'levelUp'; width: 164; height: 128; label: '+'
            enabled: setup.level < 10; onClicked: ++setup.level
        }
    }
    ColorChoice { id: choice }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    Row {
        spacing: 24
        Action {
            objectName: 'offlineBack'; width: 364; height: 130; label: 'Back'
            onClicked: setup.action({action:'lobby'})
        }
        Action {
            objectName: 'startOffline'; width: 728; height: 130; label: 'Start game'; primary: true
            onClicked: setup.action({action:'startoffline',level:setup.level,color:choice.side,size:setup.size})
        }
    }
    Text {
        objectName: 'offlineError'
        visible: !!setup.note; width: parent.width; font.pixelSize: 36
        textFormat: Text.PlainText; wrapMode: Text.Wrap; maximumLineCount: 6; elide: Text.ElideRight
        text: setup.note
    }
}
