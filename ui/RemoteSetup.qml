pragma ComponentBehavior: Bound
import QtQuick

Column {
    id: setup
    required property var session
    signal action(var intent)
    property string opponent
    property int rank
    property int year
    property int side
    property string variety
    property bool resign
    property int size: 19
    readonly property bool ranked: opponent === 'modern' || opponent === 'classical'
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
        const saved = session.options
        opponent = saved.opponent
        rank = saved.rank
        year = saved.year
        side = saved.color
        variety = saved.variety
        resign = saved.resign
        size = session.size
    }
    spacing: 18

    Row {
        spacing: 12
        Text { width: 944; text: 'Remote engine'; font.pixelSize: 76; font.bold: true }
        Stone { side: 1; anchors.verticalCenter: parent.verticalCenter }
        Stone { side: 2; anchors.verticalCenter: parent.verticalCenter }
    }
    Rectangle { width: parent.width; height: 5; color: 'black' }
    Text { text: 'AGA rules    /    7.5 komi    /    Untimed'; font.pixelSize: 38 }
    BoardSizeSelector {
        objectName: 'remoteBoardSize'
        selected: setup.size
        enabled: !setup.session.busy
        onChoose: size => setup.size = size
    }

    component Heading: Text {
        font.pixelSize: 38; font.bold: true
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
            Heading { text: 'Private IPv4 address' }
            Field {
                id: host; objectName: 'remoteHost'; width: 728
                maximumLength: 15; inputMethodHints: Qt.ImhFormattedNumbersOnly
                validator: RegularExpressionValidator { regularExpression: /[0-9.]*/ }
            }
        }
        Column {
            spacing: 10
            Heading { text: 'Port' }
            Field {
                id: port; objectName: 'remotePort'; width: 364
                maximumLength: 5; inputMethodHints: Qt.ImhDigitsOnly
                validator: RegularExpressionValidator { regularExpression: /[0-9]*/ }
            }
        }
    }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    Heading { text: 'Opponent' }
    Grid {
        columns: 2; columnSpacing: 24; rowSpacing: 16; enabled: !setup.session.busy
        Repeater {
            model: [['katago', 'KataGo'], ['modern', 'Modern human'],
                    ['classical', 'Classical human'], ['historical', 'Historical pro']]
            Action {
                required property var modelData
                width: 546; height: 108; label: modelData[1]
                primary: setup.opponent === modelData[0]
                onClicked: setup.opponent = modelData[0]
            }
        }
    }
    Item {
        width: parent.width; height: 108; enabled: !setup.session.busy
        Text {
            anchors.verticalCenter: parent.verticalCenter; visible: setup.opponent === 'katago'
            text: 'KataGo chooses moves without imitating a human.'; font.pixelSize: 35
        }
        Row {
            visible: setup.ranked; spacing: 24
            Heading { width: 332; anchors.verticalCenter: parent.verticalCenter; text: 'Rank' }
            Action {
                objectName: 'rankDown'; width: 200; height: 108; label: '−'
                enabled: setup.rank > -20; onClicked: setup.rank = setup.rank === 1 ? -1 : setup.rank - 1
            }
            Text {
                objectName: 'remoteRank'; width: 312; anchors.verticalCenter: parent.verticalCenter
                horizontalAlignment: Text.AlignHCenter; font.pixelSize: 48; font.bold: true
                text: setup.rank < 0 ? -setup.rank + 'k' : setup.rank + 'd'
            }
            Action {
                objectName: 'rankUp'; width: 200; height: 108; label: '+'
                enabled: setup.rank < 9; onClicked: setup.rank = setup.rank === -1 ? 1 : setup.rank + 1
            }
        }
        Row {
            visible: setup.opponent === 'historical'; spacing: 24
            Heading { width: 332; anchors.verticalCenter: parent.verticalCenter; text: 'Year' }
            Action { label: '−10'; width: 136; height: 108; enabled: setup.year > 1800; onClicked: setup.year = Math.max(1800, setup.year - 10) }
            Action { label: '−'; width: 128; height: 108; enabled: setup.year > 1800; onClicked: --setup.year }
            Text {
                objectName: 'remoteYear'; width: 136; anchors.verticalCenter: parent.verticalCenter
                horizontalAlignment: Text.AlignHCenter; font.pixelSize: 48; font.bold: true; text: setup.year
            }
            Action { label: '+'; width: 128; height: 108; enabled: setup.year < 2023; onClicked: ++setup.year }
            Action { label: '+10'; width: 136; height: 108; enabled: setup.year < 2023; onClicked: setup.year = Math.min(2023, setup.year + 10) }
        }
    }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    component Choices: Row {
        id: choices
        required property string title
        required property var items
        required property var selected
        signal choose(var value)
        spacing: 24; enabled: !setup.session.busy
        Heading { text: choices.title; width: 332; anchors.verticalCenter: parent.verticalCenter }
        Repeater {
            model: choices.items
            Action {
                required property var modelData
                width: (784 / choices.items.length) - 24; height: 108
                label: modelData[1]; primary: modelData[0] === choices.selected
                onClicked: choices.choose(modelData[0])
            }
        }
    }
    Choices {
        title: 'Your color'; items: [[1, 'Black'], [2, 'White'], [0, 'Random']]
        selected: setup.side; onChoose: value => setup.side = value
    }
    Choices {
        title: 'Move variety'; items: [['low', 'Low'], ['normal', 'Normal'], ['high', 'High']]
        selected: setup.variety; onChoose: value => setup.variety = value
    }
    Choices {
        title: 'Bot can resign'; items: [[true, 'Yes'], [false, 'No']]
        selected: setup.resign; onChoose: value => setup.resign = value
    }
    Text { text: 'KataGo searches up to 5 s per move and thinks on your turn.'; font.pixelSize: 34 }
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
            onClicked: setup.action({action:'startremote', host:host.text, port:Number(port.text), size:setup.size,
                                     options:{opponent:setup.opponent, rank:setup.rank, year:setup.year,
                                              color:setup.side, variety:setup.variety, resign:setup.resign}})
        }
    }
    Text {
        objectName: 'remoteError'; width: parent.width; font.pixelSize: 36
        textFormat: Text.PlainText; wrapMode: Text.Wrap; maximumLineCount: 3; elide: Text.ElideRight
        text: setup.inputHint || setup.session.note
    }
}
