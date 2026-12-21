import QtQuick

Column {
    id: setup
    required property var session
    signal action(var intent)
    property int rank
    readonly property string inputHint: {
        const parts = host.text.split('.')
        if (parts.length !== 4 || !parts.every(n => /^(0|[1-9][0-9]{0,2})$/.test(n) && Number(n) <= 255))
            return 'Enter the server’s address, for example 192.168.1.42.'
        if (Number(port.text) < 1 || Number(port.text) > 65535)
            return 'Enter a port from 1 to 65535. The default is 19190.'
        return ''
    }
    Component.onCompleted: {
        host.text = session.host
        port.text = String(session.port)
        rank = session.rank
    }
    spacing: 28

    Row {
        spacing: 12
        Text { width: 944; text: 'Remote engine'; font.pixelSize: 76; font.bold: true }
        Stone { side: 1; anchors.verticalCenter: parent.verticalCenter }
        Stone { side: 2; anchors.verticalCenter: parent.verticalCenter }
    }
    Rectangle { width: parent.width; height: 5; color: 'black' }
    Text {
        width: parent.width; font.pixelSize: 36; wrapMode: Text.Wrap
        text: 'Connect to a trusted Go Text Protocol (GTP) server over TCP. The engine must support undo and final_status_list.'
    }

    component Field: TextInput {
        id: field
        height: 112; padding: 20; verticalAlignment: TextInput.AlignVCenter
        font.pixelSize: 48; selectByMouse: true
        cursorDelegate: Rectangle { width: 3; color: 'black'; visible: field.activeFocus }
        Rectangle {
            anchors.fill: parent; color: 'transparent'
            border.width: field.activeFocus ? 7 : 2
        }
    }
    Row {
        spacing: 24; enabled: !setup.session.busy
        Column {
            spacing: 10
            Text { text: 'Private IPv4 address'; font.pixelSize: 38; font.bold: true }
            Field {
                id: host; objectName: 'remoteHost'; width: 728
                maximumLength: 15; inputMethodHints: Qt.ImhFormattedNumbersOnly
                validator: RegularExpressionValidator { regularExpression: /[0-9.]*/ }
            }
        }
        Column {
            spacing: 10
            Text { text: 'Port'; font.pixelSize: 38; font.bold: true }
            Field {
                id: port; objectName: 'remotePort'; width: 364
                maximumLength: 5; inputMethodHints: Qt.ImhDigitsOnly
                validator: RegularExpressionValidator { regularExpression: /[0-9]*/ }
            }
        }
    }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    Row {
        spacing: 24; enabled: !setup.session.busy
        Column {
            width: 524; spacing: 6; anchors.verticalCenter: parent.verticalCenter
            Text { text: 'Rank'; font.pixelSize: 42; font.bold: true }
            Text {
                width: parent.width; font.pixelSize: 33; wrapMode: Text.Wrap
                text: 'Leave on Server to use the engine’s settings. Other ranks require KataGo’s GTP extensions and HumanSL.'
            }
        }
        Action {
            objectName: 'rankDown'; width: 140; height: 128; label: '−'
            enabled: setup.rank > -20; onClicked: --setup.rank
        }
        Text {
            objectName: 'remoteRank'; width: 240; height: 128
            horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 52; font.bold: true
            text: setup.rank === 0 ? 'Server' : setup.rank < 0 ? -setup.rank + 'k' : setup.rank + 'd'
        }
        Action {
            objectName: 'rankUp'; width: 140; height: 128; label: '+'
            enabled: setup.rank < 9; onClicked: ++setup.rank
        }
    }
    ColorChoice { id: choice; enabled: !setup.session.busy }
    Text {
        width: parent.width; font.pixelSize: 38; wrapMode: Text.Wrap
        text: '19 × 19    /    Chinese rules    /    7.5 komi    /    Untimed'
    }
    Row {
        spacing: 24
        Action {
            objectName: 'remoteBack'; width: 364; height: 130; label: 'Back'
            onClicked: setup.action({action:'lobby'})
        }
        Action {
            objectName: 'startRemote'; width: 728; height: 130; primary: true
            label: setup.session.busy ? 'Connecting…' : 'Start game'
            enabled: !setup.session.busy && !setup.inputHint
            onClicked: setup.action({action:'startremote', host:host.text, port:Number(port.text), color:choice.side, rank:setup.rank})
        }
    }
    Text {
        objectName: 'remoteError'; width: parent.width; font.pixelSize: 36
        textFormat: Text.PlainText; wrapMode: Text.Wrap; maximumLineCount: 4; elide: Text.ElideRight
        text: setup.inputHint || setup.session.note
    }
}
