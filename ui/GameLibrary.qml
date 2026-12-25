pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: library
    required property var session
    signal action(var intent)
    readonly property var list: session.library
    readonly property int span: width - 120

    Text {
        x: 60; y: 48; height: 100; verticalAlignment: Text.AlignVCenter
        text: 'Game Library'; font.pixelSize: 76; font.bold: true
    }
    Action {
        objectName: 'libraryHome'; x: parent.width - width - 60; y: 48; width: 440
        label: 'Back to main lobby'; onClicked: library.action({action:'home'})
    }
    Text {
        x: 60; y: 168; width: library.span; height: 64
        font.pixelSize: 38; minimumPixelSize: 30; fontSizeMode: Text.HorizontalFit
        textFormat: Text.PlainText; font.bold: !!library.session.note
        text: library.session.note || (library.list.count ? 'Newest first   /   Tap a game to review' : 'No saved games yet.')
    }
    Repeater {
        model: library.list.rows
        Item {
            id: entry
            required property int index
            required property var modelData
            objectName: 'gameRow' + index
            x: 60; y: 252 + index * height; width: library.span; height: 180
            Rectangle { width: parent.width; height: 3; color: 'black' }
            SavedPlayers { y: 18; width: parent.width; game: entry.modelData }
            Text { x: 68; y: 100; font.pixelSize: 38; text: entry.modelData.date }
            Text { x: 402; y: 100; font.pixelSize: 38; text: entry.modelData.source }
            Text { x: 726; y: 100; font.pixelSize: 38; text: entry.modelData.size + '×' + entry.modelData.size }
            Text {
                y: 100; anchors.right: parent.right; width: 332; horizontalAlignment: Text.AlignRight
                font.pixelSize: 38; font.bold: true; elide: Text.ElideRight; text: entry.modelData.result
            }
            MouseArea {
                anchors.fill: parent
                onClicked: library.action({action:'review', id:entry.modelData.id})
            }
        }
    }
    Item {
        x: 60; y: 1732; width: library.span; height: 100; visible: library.list.pages > 1
        Action {
            objectName: 'previousPage'; label: 'Previous'; enabled: library.list.page > 0
            onClicked: library.action({action:'page', page:library.list.page - 1})
        }
        Text {
            anchors.centerIn: parent; font.pixelSize: 40
            text: 'Page ' + (library.list.page + 1) + ' of ' + library.list.pages
        }
        Action {
            objectName: 'nextPage'; anchors.right: parent.right; label: 'Next'
            enabled: library.list.page + 1 < library.list.pages
            onClicked: library.action({action:'page', page:library.list.page + 1})
        }
    }
}
