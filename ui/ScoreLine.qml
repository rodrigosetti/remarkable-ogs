pragma Strict
pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: line
    required property int side
    required property bool japanese
    required property bool adjusted
    required property string territory
    required property string added
    required property string subtotal
    required property string handicap
    required property string komi
    required property string total
    readonly property int column: adjusted ? 143 : 172
    width: column * 5 + (adjusted ? column : 0)
    height: 112

    component Amount: Item {
        id: cell
        required property string label
        required property string amount
        property bool total: false
        property string valueName
        width: line.column; height: line.height
        Text {
            width: parent.width; y: 8
            horizontalAlignment: Text.AlignHCenter
            text: cell.label; font.pixelSize: 27; font.bold: cell.total
        }
        Text {
            objectName: cell.valueName
            x: cell.total ? 12 : 0; y: 38; width: parent.width - x; height: 66
            horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
            text: cell.amount
            font.pixelSize: cell.total ? 57 : 45; font.bold: cell.total
            fontSizeMode: Text.Fit; minimumPixelSize: 32
        }
    }
    Row {
        Amount { label: 'Territory'; amount: line.territory }
        Amount { label: line.japanese ? 'Prisoners' : 'Stones'; amount: line.added }
        Amount { label: line.japanese ? 'Subtotal' : 'Area'; amount: line.subtotal }
        Amount { label: 'Handicap'; amount: line.handicap; visible: line.adjusted }
        Amount { label: 'Komi'; amount: line.komi }
        Amount {
            label: 'Total'; total: true; amount: line.total
            valueName: line.side === 1 ? 'blackTotal' : 'whiteTotal'
            Rectangle { y: 12; width: 3; height: 88; color: 'black' }
        }
    }
}
