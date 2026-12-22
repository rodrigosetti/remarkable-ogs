import QtQuick
import QtTest
import '../../ui'

Item {
    id: surface
    width: 480; height: 50
    BoardSizeSelector { id: selector; transformOrigin: Item.TopLeft; scale: 0.5 }
    SignalSpy { id: choices; target: selector; signalName: 'choose' }
    TestCase {
        name: 'BoardSizeSelector'
        when: windowShown

        function verifySelection(index) {
            const image = grabImage(surface)
            for (let i = 0; i < 3; ++i)
                compare(image.red(164 * i + 12, 12), i === index ? 0 : 255)
        }
        function test_choices() {
            verifySelection(2)
            const labels = []
            for (let i = 0; i < selector.children.length; ++i) {
                const label = selector.children[i].label
                if (label !== undefined)
                    labels.push(label)
            }
            compare(labels, ['9×9', '13×13', '19×19'])
            for (let i = 0; i < 3; ++i) {
                mouseClick(surface, 164 * i + 76, 25)
                const size = [9, 13, 19][i]
                compare(choices.count, i + 1)
                compare(choices.signalArguments[i][0], size)
                selector.selected = size
                verifySelection(i)
            }
        }
    }
}
