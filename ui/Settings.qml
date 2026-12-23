import QtQuick

Column {
    id: settings
    required property var session
    signal action(var intent)
    spacing: 28

    Item {
        width: parent.width; height: 112
        Text {
            anchors.left: parent.left; anchors.verticalCenter: parent.verticalCenter
            text: 'Settings'; font.pixelSize: 76; font.bold: true
        }
        Action {
            objectName: 'settingsBack'; label: 'Back'; width: 304; height: parent.height
            anchors.right: parent.right
            onClicked: settings.action({action:'backfromsettings'})
        }
    }
    Rectangle { width: parent.width; height: 5; color: 'black' }
    Text {
        visible: text.length > 0
        width: parent.width; wrapMode: Text.Wrap; textFormat: Text.PlainText
        font.pixelSize: 36; text: settings.session.note || ''
    }
}
