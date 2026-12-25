pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: library
    required property var session
    signal action(var intent)
    readonly property var list: session.library
    readonly property int span: width - 120
    readonly property bool selecting: !!list.selecting
    readonly property bool confirming: !!list.confirmation

    Text {
        x: 60; y: 48; height: 100; verticalAlignment: Text.AlignVCenter
        text: 'Game Library'; font.pixelSize: 76; font.bold: true
    }
    Action {
        objectName: 'libraryHome'; x: parent.width - width - 60; y: 48; width: 440
        visible: !library.selecting
        label: 'Back to main lobby'; onClicked: library.action({action:'home'})
    }
    Action {
        x: 640; y: 48; width: 240; visible: !library.selecting && library.list.count > 0
        label: 'Select'; onClicked: library.action({action:'selectgames'})
    }
    Action {
        x: 708; y: 48; visible: library.selecting && !library.confirming
        label: 'Cancel'; onClicked: library.action({action:'cancelselection'})
    }
    Action {
        x: 1040; y: 48; visible: library.selecting && !library.confirming
        label: 'Delete'; primary: true; enabled: library.list.selectedCount > 0
        onClicked: library.action({action:'requestdelete'})
    }
    Text {
        x: 60; y: 168; width: library.span; height: 64
        font.pixelSize: 38; minimumPixelSize: 30; fontSizeMode: Text.HorizontalFit
        textFormat: Text.PlainText; font.bold: !!library.session.note
        text: library.selecting ? library.list.selectedCount + ' selected   /   Tap games to select or deselect'
              : library.session.note || (library.list.count ? 'Newest first   /   Tap a game to review' : 'No saved games yet.')
    }
    Text {
        x: 60; y: 252; visible: library.list.count === 0 && !!library.session.note
        text: 'No saved games yet.'; font.pixelSize: 38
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
            Rectangle {
                y: 56; width: 52; height: 52; border.width: 4
                visible: library.selecting
                color: entry.modelData.selected ? 'black' : 'white'
                Text {
                    anchors.centerIn: parent; text: '✓'; color: 'white'; font.pixelSize: 40
                    visible: entry.modelData.selected
                }
            }
            Item {
                x: library.selecting ? 84 : 0; width: parent.width - x; height: parent.height
                SavedPlayers { y: 18; width: parent.width; game: entry.modelData }
                Text { x: 68; y: 100; font.pixelSize: 38; text: entry.modelData.date }
                Text { x: 402; y: 100; font.pixelSize: 38; text: entry.modelData.source }
                Text { x: 726; y: 100; font.pixelSize: 38; text: entry.modelData.size + '×' + entry.modelData.size }
                Text {
                    y: 100; anchors.right: parent.right; width: 270; horizontalAlignment: Text.AlignRight
                    font.pixelSize: 38; font.bold: true; elide: Text.ElideRight; text: entry.modelData.result
                }
            }
            MouseArea {
                anchors.fill: parent; enabled: !library.confirming
                onClicked: library.action({action: library.selecting ? 'toggleselection' : 'review', id:entry.modelData.id})
            }
        }
    }
    Item {
        x: 60; y: 1732; width: library.span; height: 100; visible: library.list.pages > 1
        enabled: !library.confirming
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
    Rectangle {
        anchors.fill: parent; visible: library.confirming; color: '#99000000'
        MouseArea { anchors.fill: parent }
        Rectangle {
            anchors.centerIn: parent; width: 1024; height: 438; color: 'white'; border.width: 5
            Text {
                x: 60; y: 48; width: parent.width - 120; height: 126
                text: library.list.confirmation || ''; textFormat: Text.PlainText
                font.pixelSize: 60; font.bold: true; wrapMode: Text.Wrap
                maximumLineCount: 2; elide: Text.ElideRight
            }
            Text {
                x: 60; y: 194; width: parent.width - 120
                text: 'Removes only the local copy. OGS is unchanged.'
                font.pixelSize: 38; wrapMode: Text.WordWrap
            }
            Action {
                x: 60; y: 294; label: 'Keep games'
                onClicked: library.action({action:'canceldelete'})
            }
            Action {
                x: parent.width - width - 60; y: 294; width: 380; label: 'Confirm delete'; primary: true
                onClicked: library.action({action:'confirmdelete'})
            }
        }
    }
}
