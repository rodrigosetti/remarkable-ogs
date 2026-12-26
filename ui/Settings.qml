pragma Strict
import QtQuick

Column {
    id: settings
    required property bool tapToPlay
    required property bool showCoordinates
    required property bool autoAdvance
    required property string note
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
    Text { text: 'Board'; font.pixelSize: 48; font.bold: true }
    ToggleRow {
        width: parent.width
        label: 'Show coordinates'
        description: 'Show letters along the top and numbers down the left of the board.'
        checked: settings.showCoordinates
        onToggled: checked => settings.action({action:'setpreference', key:'show-coordinates', enabled:checked})
    }
    Text {
        width: parent.width; wrapMode: Text.Wrap
        text: 'Live, offline and remote games'; font.pixelSize: 48; font.bold: true
    }
    ToggleRow {
        width: parent.width
        label: 'Tap to play'
        description: 'Lift your finger to play the stone without tapping Play.'
        checked: settings.tapToPlay
        onToggled: checked => settings.action({action:'setpreference', key:'tap-to-play', enabled:checked})
    }
    Text { text: 'Correspondence'; font.pixelSize: 48; font.bold: true }
    ToggleRow {
        width: parent.width
        label: 'Auto-advance'
        description: 'After playing, open the next game needing attention or return to the game list.'
        checked: settings.autoAdvance
        onToggled: checked => settings.action({action:'setpreference', key:'auto-advance', enabled:checked})
    }
    Text {
        visible: text.length > 0
        width: parent.width; wrapMode: Text.Wrap; textFormat: Text.PlainText
        font.pixelSize: 36; text: settings.note
    }
}
