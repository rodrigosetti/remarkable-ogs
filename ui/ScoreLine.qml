import QtQuick

Item {
    id: line
    required property var score
    required property int side
    readonly property var entry: score.rows[side - 1]
    readonly property bool adjusted: score.rows[0].handicap !== 0 || score.rows[1].handicap !== 0
    readonly property int column: adjusted ? 143 : 172
    width: column * 5 + (adjusted ? column : 0)
    height: 112

    component Amount: Item {
        property string label
        property var amount
        property bool total: false
        property string valueName
        width: line.column; height: line.height
        Text {
            width: parent.width; y: 8
            horizontalAlignment: Text.AlignHCenter
            text: parent.label; font.pixelSize: 27; font.bold: parent.total
        }
        Text {
            objectName: parent.valueName
            x: parent.total ? 12 : 0; y: 38; width: parent.width - x; height: 66
            horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
            text: parent.amount === null ? '—' : parent.amount
            font.pixelSize: parent.total ? 57 : 45; font.bold: parent.total
            fontSizeMode: Text.Fit; minimumPixelSize: 32
        }
    }
    Row {
        Amount { label: 'Territory'; amount: line.entry.territory }
        Amount { label: line.score.japanese ? 'Prisoners' : 'Stones'; amount: line.entry.added }
        Amount {
            label: line.score.japanese ? 'Subtotal' : 'Area'
            amount: line.entry.territory === null || line.entry.added === null ? null : line.entry.territory + line.entry.added
        }
        Amount { label: 'Handicap'; amount: line.entry.handicap; visible: line.adjusted }
        Amount { label: 'Komi'; amount: line.entry.komi }
        Amount {
            label: 'Total'; total: true; amount: line.entry.total
            valueName: line.side === 1 ? 'blackTotal' : 'whiteTotal'
            Rectangle { y: 12; width: 3; height: 88; color: 'black' }
        }
    }
}
