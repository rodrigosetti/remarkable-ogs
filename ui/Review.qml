pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: review
    required property var session
    required property Board grid
    signal action(var intent)
    readonly property var position: session.review
    readonly property bool canGoBack: session.moveNo > 0
    readonly property bool canGoForward: session.moveNo < position.total
    readonly property bool trying: position.trialCount > 0
    readonly property bool annotating: !!position.annotating
    readonly property string comment: annotating ? commentEditor.text : position.comment || ''
    readonly property var choices: annotating ? [] : position.choices || []
    property string tool: 'triangle'
    property bool commentOpen: false

    onAnnotatingChanged: {
        if (annotating) {
            commentEditor.text = position.comment || ''
            tool = 'triangle'
        }
    }

    function openComment(): void {
        if (!annotating) commentEditor.text = comment
        commentScroll.contentY = 0
        commentOpen = true
        if (annotating) {
            commentEditor.forceActiveFocus()
            InputMethod.show()
        }
    }

    function closeComment(keep: bool): void {
        if (keep) InputMethod.commit()
        else InputMethod.reset()
        review.forceActiveFocus()
        InputMethod.hide()
        commentOpen = false
    }

    Connections {
        target: review.grid
        function onAnnotate(point: int): void {
            if (review.annotating && !review.commentOpen)
                review.action({action:'annotationmark', point:point, tool:review.tool})
        }
    }
    readonly property int passIndex: choices.findIndex(choice => choice.point === null)
    readonly property int nextIndex: choices.findIndex(choice => choice.selected)
    readonly property bool confirming: !!position.confirmingExit

    function letter(index: int): string {
        let label = ''
        while (index >= 0) {
            label = String.fromCharCode(65 + index % 26) + label
            index = Math.floor(index / 26) - 1
        }
        return label
    }

    // Visual only: the board handles press, drag, cancellation and release.
    Repeater {
        model: review.choices
        Rectangle {
            id: marker
            required property int index
            required property var modelData
            readonly property int point: modelData.point ?? -1
            visible: point >= 0
            readonly property bool sharesPoint: !!review.position.marks?.[point]
            // Board.hit snaps at half a pitch; the entire badge must belong to this point.
            readonly property real offset: sharesPoint ? review.grid.pitch * 0.33 : 0
            width: sharesPoint ? review.grid.pitch * 0.30 : Math.round(review.grid.pitch * 0.72)
            height: width
            x: review.grid.x + review.grid.intersection(point % review.grid.size) - width / 2 + offset
            y: review.grid.y + review.grid.intersection(Math.floor(point / review.grid.size)) - height / 2 - offset
            color: 'white'; border.width: sharesPoint ? 2 : 4; radius: sharesPoint ? 3 : 6
            Text {
                objectName: 'reviewMarker' + marker.point
                anchors.fill: parent; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                font.pixelSize: Math.round(marker.width * 0.72); font.bold: true
                fontSizeMode: Text.HorizontalFit; minimumPixelSize: marker.sharesPoint ? 10 : 18
                text: review.letter(marker.index)
            }
        }
    }

    Rectangle {
        width: parent.width; height: 112; color: 'black'; z: 2
        Text {
            x: 48; height: parent.height; verticalAlignment: Text.AlignVCenter
            width: (legend.visible ? legend.x : annotateButton.visible ? annotateButton.x
                                   : backButton.visible ? backButton.x : cancelButton.x) - x - 16
            font.pixelSize: 44; font.bold: true; color: 'white'; elide: Text.ElideRight
            fontSizeMode: Text.HorizontalFit; minimumPixelSize: 30
            text: review.annotating ? 'ANNOTATE   /   MOVE ' + review.session.moveNo
                  : review.trying ? 'UNSAVED VARIATION   /   +' + review.position.trialCount
                  : (review.position.variation ? 'VARIATION' : 'REVIEW') + '   /   ' +
                    review.session.size + '×' + review.session.size + '   /   ' + review.session.result
        }
        Text {
            id: legend
            anchors.right: annotateButton.left; anchors.rightMargin: 16
            width: 260; height: parent.height; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 36; fontSizeMode: Text.HorizontalFit; minimumPixelSize: 28
            font.bold: true; color: 'white'
            visible: annotateButton.visible && !!review.choices[0]?.actual
            text: 'A: Actual game'
        }
        Action {
            id: annotateButton
            anchors.right: backButton.left; anchors.rightMargin: 12
            y: 6; width: 224; label: 'Annotate'
            visible: !review.annotating && !review.trying && !review.commentOpen
            onClicked: review.action({action:'annotate'})
        }
        Action {
            id: backButton
            objectName: 'reviewBack'; x: 1094; y: 6; width: 304; label: 'Back to library'
            visible: !review.annotating && !review.commentOpen
            enabled: !review.confirming
            onClicked: review.action({action:'backtolibrary'})
        }
        Action {
            id: cancelButton
            x: 906; y: 6; width: 236; label: 'Cancel'
            visible: review.annotating
            onClicked: {
                if (review.commentOpen) review.closeComment(false)
                review.action({action:'cancelannotation'})
            }
        }
        Action {
            x: 1154; y: 6; width: 244; label: 'Save'; primary: true; border.color: 'white'
            visible: review.annotating
            onClicked: {
                if (review.commentOpen) review.closeComment(true)
                review.action({action:'saveannotation', comment:commentEditor.text})
            }
        }
    }
    SavedPlayers {
        x: 48; y: 138; width: (mainLine.visible ? mainLine.x : 1356) - x - 16
        visible: !review.commentOpen && !review.annotating && !review.trying && !review.session.note
        game: review.session
    }
    Action {
        id: mainLine
        x: 930; y: 123; width: 426
        visible: !review.commentOpen && !review.annotating && !review.trying && !!review.position.variation
        label: 'Return to main line'; onClicked: review.action({action:'mainline'})
    }
    Text {
        x: 48; y: 112; width: (mainLine.visible ? mainLine.x : 1356) - x - 16; height: 122
        verticalAlignment: Text.AlignVCenter; fontSizeMode: Text.HorizontalFit; minimumPixelSize: 24
        visible: !review.commentOpen && !review.annotating && (review.trying || !!review.session.note)
        font.pixelSize: 38; font.bold: !!review.session.note
        textFormat: Text.PlainText
        text: review.session.note || 'Play on, step back, or save this line. The actual game stays unchanged.'
    }
    Row {
        x: 48; y: 123; spacing: 12; visible: review.annotating && !review.commentOpen
        Repeater {
            model: ['Triangle', 'Circle', 'Square', 'Cross', 'Erase']
            Action {
                required property string modelData
                width: 250; label: modelData
                primary: review.tool === modelData.toLowerCase()
                onClicked: review.tool = modelData.toLowerCase()
            }
        }
    }
    Item {
        x: 48; y: 1518; width: 1308; height: 112; visible: !review.trying && !review.commentOpen
        Rectangle { width: parent.width; height: 3; color: 'black' }
        Text {
            x: 0; width: 916; anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText; wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight
            font.pixelSize: 35; font.bold: !!review.session.note && review.annotating
            text: review.annotating && review.session.note ? review.session.note
                : review.comment || (review.annotating
                  ? 'Tap an intersection to mark it. Tap the same mark again to remove it.'
                  : 'No comment')
        }
        Action {
            anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
            width: 366; label: review.annotating ? 'Edit comment' : 'Read comment'
            visible: review.annotating || !!review.comment
            onClicked: review.openComment()
        }
    }
    Item {
        x: 48; y: 1638; width: review.annotating ? 1308 : 1040; height: 108
        visible: !review.commentOpen
        Text {
            anchors.verticalCenter: parent.verticalCenter; font.pixelSize: 40; font.bold: true
            text: 'Move ' + review.session.moveNo + (review.trying ? '' : ' / ' + review.position.total)
        }
        Text {
            anchors.centerIn: parent; font.pixelSize: 40
            text: review.session.turn === 1 ? 'Black to play' : 'White to play'
        }
        Text {
            anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; font.pixelSize: 40
            text: !review.position.vertex ? 'Start position' : 'Last: ' +
                  (review.position.lastBlack ? 'Black ' : 'White ') + review.position.vertex
        }
    }
    Action {
        objectName: 'reviewPass'; x: 1112; y: 1642; width: 244
        enabled: !review.confirming
        visible: !review.annotating && !review.commentOpen
        label: review.passIndex < 0 ? 'Pass' : review.letter(review.passIndex) + ': Pass'
        onClicked: review.action({action:'trialpass'})
    }
    component Step: Action {
        required property string step
        objectName: 'review-' + step; width: 208
        onClicked: review.action({action:'navigate', step:step})
    }
    Row {
        x: 48; y: 1752; spacing: 12
        visible: !review.commentOpen && !review.annotating && !review.trying
        Step { label: 'First'; step: 'first'; enabled: review.canGoBack }
        Step { label: '−10'; step: 'backten'; enabled: review.canGoBack }
        Step { label: 'Previous'; step: 'previous'; enabled: review.canGoBack; primary: true }
        Step {
            label: review.nextIndex < 0 ? 'Next' : 'Next: ' + review.letter(review.nextIndex)
            step: 'next'; enabled: review.canGoForward; primary: true
        }
        Step { label: '+10'; step: 'forwardten'; enabled: review.canGoForward }
        Step { label: 'Last'; step: 'last'; enabled: review.canGoForward }
    }
    Row {
        x: 48; y: 1752; spacing: 16; visible: review.trying
        enabled: !review.confirming
        Action { width: 380; label: 'Step back'; onClicked: review.action({action:'trialback'}) }
        Action { width: 352; label: 'Discard'; onClicked: review.action({action:'discardtrial'}) }
        Action {
            width: 544; label: 'Save variation'; primary: true
            onClicked: review.action({action:'savevariation'})
        }
    }
    Rectangle {
        y: 112; width: parent.width; height: parent.height - y; z: 1
        visible: review.commentOpen
        color: 'white'
        MouseArea { anchors.fill: parent }
        Text {
            x: 48; y: 26; height: 100; verticalAlignment: Text.AlignVCenter
            font.pixelSize: 52; font.bold: true
            text: 'Comment   /   Move ' + review.session.moveNo
        }
        Row {
            anchors.right: parent.right; anchors.rightMargin: 48; y: 26; spacing: 12
            Action {
                width: 318; label: 'Clear comment'; visible: review.annotating
                enabled: commentEditor.text.length > 0
                onClicked: {
                    InputMethod.reset()
                    commentEditor.clear()
                }
            }
            Action { width: 252; label: 'Done'; primary: true; onClicked: review.closeComment(true) }
        }
        Rectangle {
            x: 48; y: 154; width: 1308; height: 474; border.width: 3
            Flickable {
                id: commentScroll
                anchors.fill: parent; anchors.margins: 4
                clip: true; contentWidth: width; contentHeight: Math.max(height, commentEditor.height)
                boundsBehavior: Flickable.StopAtBounds
                TextEdit {
                    id: commentEditor
                    objectName: 'reviewComment'
                    width: parent.width; height: Math.max(commentScroll.height, contentHeight + 40)
                    padding: 20; font.pixelSize: 40
                    readOnly: !review.annotating; selectByMouse: true
                    textFormat: TextEdit.PlainText; wrapMode: TextEdit.Wrap
                    onCursorRectangleChanged: {
                        if (!activeFocus) return
                        if (cursorRectangle.y < commentScroll.contentY)
                            commentScroll.contentY = cursorRectangle.y
                        const bottom = cursorRectangle.y + cursorRectangle.height
                        if (bottom > commentScroll.contentY + commentScroll.height)
                            commentScroll.contentY = bottom - commentScroll.height
                    }
                }
            }
        }
    }
    Rectangle {
        anchors.fill: parent; z: 3; color: '#99000000'; visible: review.confirming
        MouseArea { anchors.fill: parent }
        Rectangle {
            anchors.centerIn: parent; width: 1024; height: dialog.height + 112; border.width: 5
            Column {
                id: dialog
                x: 60; y: 56; width: 904; spacing: 24
                Text {
                    font.pixelSize: 54; font.bold: true
                    text: 'Discard unsaved moves?'
                }
                Text { font.pixelSize: 38; text: 'Your saved game will not change.' }
                Row {
                    spacing: 24
                    Action { width: 440; label: 'Keep trying'; onClicked: review.action({action:'keeptrying'}) }
                    Action {
                        width: 440; label: 'Discard and exit'
                        onClicked: review.action({action:'discardandexit'})
                    }
                }
            }
        }
    }
}
