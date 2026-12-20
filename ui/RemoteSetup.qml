import QtQuick

Column {
    id: setup
    required property var session
    signal action(var intent)
    property int rank
    property TextInput selected: host
    readonly property string inputHint: {
        const parts = host.text.split('.')
        if (parts.length !== 4 || !parts.every(n => /^(0|[1-9][0-9]{0,2})$/.test(n) && Number(n) <= 255))
            return 'Enter the Mac’s IPv4 address, for example 192.168.1.42.'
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
        text: 'Run make katago on your Mac. Use the same trusted Wi-Fi and enter the address and port shown on the Mac.'
    }

    component Field: TextInput {
        id: field
        height: 112; padding: 20; verticalAlignment: TextInput.AlignVCenter
        font.pixelSize: 48; selectByMouse: true
        cursorDelegate: Rectangle { width: 3; color: 'black'; visible: field.activeFocus }
        onActiveFocusChanged: if (activeFocus) setup.selected = field
        Rectangle {
            anchors.fill: parent; color: 'transparent'
            border.width: setup.selected === field ? 7 : 2
        }
    }
    Column {
        width: parent.width; spacing: 18; enabled: !setup.session.busy
        Row {
            spacing: 24
            Column {
                spacing: 10
                Text { text: 'Mac IPv4 address'; font.pixelSize: 38; font.bold: true }
                Field {
                    id: host; objectName: 'remoteHost'; width: 574; focus: true
                    maximumLength: 15; inputMethodHints: Qt.ImhFormattedNumbersOnly
                    validator: RegularExpressionValidator { regularExpression: /[0-9.]*/ }
                }
            }
            Column {
                spacing: 10
                Text { text: 'Port'; font.pixelSize: 38; font.bold: true }
                Field {
                    id: port; objectName: 'remotePort'; width: 286
                    maximumLength: 5; inputMethodHints: Qt.ImhDigitsOnly
                    validator: RegularExpressionValidator { regularExpression: /[0-9]*/ }
                }
            }
            Action {
                width: 208; height: 112; anchors.bottom: parent.bottom; label: 'Clear'
                onClicked: setup.selected.clear()
            }
        }
        Grid {
            columns: 3; spacing: 18
            Repeater {
                model: ['1','2','3','4','5','6','7','8','9','.','0','Delete']
                Action {
                    required property string modelData
                    width: 360; label: modelData
                    enabled: label !== '.' || setup.selected === host
                    onClicked: {
                        const field = setup.selected
                        if (field.selectedText) field.remove(field.selectionStart, field.selectionEnd)
                        else if (label === 'Delete' && field.cursorPosition > 0)
                            field.remove(field.cursorPosition - 1, field.cursorPosition)
                        if (label !== 'Delete') field.insert(field.cursorPosition, label)
                    }
                }
            }
        }
    }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    Row {
        spacing: 24; enabled: !setup.session.busy
        Column {
            width: 524; spacing: 6; anchors.verticalCenter: parent.verticalCenter
            Text { text: 'KataGo rank'; font.pixelSize: 42; font.bold: true }
            Text { text: 'Server uses the Mac’s settings.\nOther ranks need HumanSL.'; font.pixelSize: 33 }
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
