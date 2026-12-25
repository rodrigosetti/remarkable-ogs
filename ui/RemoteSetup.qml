pragma Strict
pragma ComponentBehavior: Bound
import QtQuick

Column {
    id: setup
    required property bool busy
    required property string note
    property alias address: host.text
    property alias portText: port.text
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
        enabled: !setup.busy
        onChoose: size => setup.size = size
    }

    component Heading: Text {
        font.pixelSize: 38; font.bold: true
    }
    function finishEditing(): void {
        InputMethod.commit()
        setup.forceActiveFocus()
        InputMethod.hide()
    }
    MouseArea {
        id: outside
        parent: setup.parent
        anchors.fill: parent
        z: 1
        visible: host.activeFocus || port.activeFocus
        onPressed: mouse => {
            // Let the same press reach the field or button underneath.
            mouse.accepted = false
            if (!host.contains(host.mapFromItem(outside, mouse.x, mouse.y))
                    && !port.contains(port.mapFromItem(outside, mouse.x, mouse.y))
                    && !done.contains(done.mapFromItem(outside, mouse.x, mouse.y)))
                setup.finishEditing()
        }
    }
    component Field: TextInput {
        id: field
        height: 112; padding: 20; verticalAlignment: TextInput.AlignVCenter
        font.pixelSize: 48; selectByMouse: true
        onAccepted: setup.finishEditing()
        cursorDelegate: Component {
            Rectangle { width: 3; color: 'black'; visible: field.activeFocus }
        }
        Rectangle {
            anchors.fill: parent; color: 'transparent'
            border.width: field.activeFocus ? 7 : 2
        }
    }
    Row {
        spacing: 24; enabled: !setup.busy
        Column {
            spacing: 10
            Heading { text: 'Private IPv4 address' }
            Field {
                id: host; objectName: 'remoteHost'; width: 624
                maximumLength: 15; inputMethodHints: Qt.ImhFormattedNumbersOnly
                validator: RegularExpressionValidator { regularExpression: /[0-9.]*/ }
            }
        }
        Column {
            spacing: 10
            Heading { text: 'Port' }
            Field {
                id: port; objectName: 'remotePort'; width: 232
                maximumLength: 5; inputMethodHints: Qt.ImhDigitsOnly
                validator: RegularExpressionValidator { regularExpression: /[0-9]*/ }
            }
        }
        Action {
            id: done
            anchors.bottom: parent.bottom
            width: 212; height: host.height; label: 'Done'; primary: true
            visible: outside.visible
            onClicked: setup.finishEditing()
        }
    }
    Rectangle { width: parent.width; height: 3; color: 'black' }
    Heading { text: 'Opponent' }
    component Opponent: Action {
        required property string profile
        width: 546; height: 108
        primary: setup.opponent === profile
        onClicked: setup.opponent = profile
    }
    Grid {
        columns: 2; columnSpacing: 24; rowSpacing: 16; enabled: !setup.busy
        Opponent { profile: 'katago'; label: 'KataGo' }
        Opponent { profile: 'modern'; label: 'Modern human' }
        Opponent { profile: 'classical'; label: 'Classical human' }
        Opponent { profile: 'historical'; label: 'Historical pro' }
    }
    Item {
        width: parent.width; height: 108; enabled: !setup.busy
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
        required property list<string> labels
        required property int selected
        signal choose(int index)
        spacing: 24; enabled: !setup.busy
        Heading { text: choices.title; width: 332; anchors.verticalCenter: parent.verticalCenter }
        Repeater {
            model: choices.labels
            Action {
                required property int index
                required property string modelData
                width: (784 / choices.labels.length) - 24; height: 108
                label: modelData; primary: index === choices.selected
                onClicked: choices.choose(index)
            }
        }
    }
    Choices {
        title: 'Your color'; labels: ['Black', 'White', 'Random']
        readonly property list<int> colors: [1, 2, 0]
        selected: colors.indexOf(setup.side); onChoose: index => setup.side = colors[index]
    }
    Choices {
        title: 'Move variety'; labels: ['Low', 'Normal', 'High']
        readonly property list<string> levels: ['low', 'normal', 'high']
        selected: levels.indexOf(setup.variety); onChoose: index => setup.variety = levels[index]
    }
    Choices {
        title: 'Bot can resign'; labels: ['Yes', 'No']
        selected: setup.resign ? 0 : 1; onChoose: index => setup.resign = index === 0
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
            label: setup.busy ? 'Connecting…' : 'Start game'
            enabled: !setup.busy && !setup.inputHint
            onClicked: setup.action({action:'startremote', host:host.text, port:Number(port.text), size:setup.size,
                                     options:{opponent:setup.opponent, rank:setup.rank, year:setup.year,
                                              color:setup.side, variety:setup.variety, resign:setup.resign}})
        }
    }
    Text {
        objectName: 'remoteError'; width: parent.width; font.pixelSize: 36
        textFormat: Text.PlainText; wrapMode: Text.Wrap; maximumLineCount: 3; elide: Text.ElideRight
        text: setup.inputHint || setup.note
    }
}
