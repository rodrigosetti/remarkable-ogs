import QtQuick

// itemAt() exposes a generic Item. Qt's AOT compiler cannot resolve mutable
// delegate properties through it, so keep JSON-to-stone updates here.
Repeater {
    property int changes: 0
    property bool counted: false

    function at(index: int): int { return (itemAt(index) as Stone).side }
    function put(index: int, color: int): void {
        const item = itemAt(index) as Stone
        if (item.side !== color) { item.side = color; changes++ }
    }
    function sync(cells: var): void {
        for (let i = 0; i < count; ++i) put(i, cells[i])
    }
    function delta(items: var): void {
        for (const [i, color] of items) put(i, color)
    }
    function showScore(score: var): void {
        if (!score && !counted) return
        counted = !!score
        for (let i = 0; i < count; ++i) {
            const item = itemAt(i) as Stone
            const mark = score ? score.markers[i] : 0
            if (item.mark !== mark) item.mark = mark
        }
    }
}
