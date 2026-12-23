pragma Strict
import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 936
    id: fixture
    property bool saved: false
    ToggleRow {
        id: row
        width: 1116; scale: 0.5; transformOrigin: Item.TopLeft
        label: 'Example setting'
        description: 'A longer description wraps beside the state indicator without taking away its tap target.'
        checked: fixture.saved
        onToggled: checked => fixture.saved = checked
    }
    SignalSpy { id: toggles; target: row; signalName: 'toggled' }
    TestCase {
        name: 'ToggleRow'
        when: windowShown

        function test_entireRowTogglesAndDisplaysSavedState(): void {
            compare(row.checked, false)
            mouseClick(row, 48, row.height / 2)
            compare(toggles.count, 1)
            compare(row.checked, true)
            mouseClick(row, row.width - 48, row.height / 2)
            compare(toggles.count, 2)
            compare(row.checked, false)
            row.enabled = false
            mouseClick(row, 48, row.height / 2)
            compare(toggles.count, 2)
        }
    }
}
