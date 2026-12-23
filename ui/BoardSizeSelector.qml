pragma Strict
pragma ComponentBehavior: Bound
import QtQuick

Row {
    id: selector
    property int selected: 19
    signal choose(int size)
    spacing: 24

    Repeater {
        model: [9, 13, 19]
        Action {
            required property int modelData
            label: modelData + '×' + modelData
            primary: selector.selected === modelData
            onClicked: selector.choose(modelData)
        }
    }
}
