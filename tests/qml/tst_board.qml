import QtQuick
import QtTest
import '../../ui'

Item {
    width: 702; height: 702
    Board { id: board; transformOrigin: Item.TopLeft; scale: 0.5; playable: true }
    TestCase {
        name: 'Board'
        when: windowShown
        function test_corners() {
            for (const p of [0,18,342,360]) {
                mouseClick(board.parent, 27 + (p%19)*36, 27 + Math.floor(p/19)*36)
                compare(board.preview, p)
            }
        }
        function test_occupied() {
            board.put(20,2)
            mouseClick(board,126,126)
            compare(board.preview,-1)
            compare(board.at(20),2)
        }
        function test_drag() {
            mousePress(board,54,54)
            mouseMove(board,270,270)
            compare(board.preview,60)
            mouseRelease(board,-20,270)
            compare(board.preview,-1)
            compare(board.at(60),0)
        }
    }
}
