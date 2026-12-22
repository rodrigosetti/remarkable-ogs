import QtQuick

Text {
    id: label
    property string player
    property string rank
    readonly property string suffix: rank ? ' [' + rank + ']' : ''
    readonly property string nameText: suffix && player.endsWith(suffix) ? player.slice(0, -suffix.length) : player
    readonly property string fullText: nameText + suffix
    Accessible.name: fullText
    textFormat: Text.PlainText
    text: nameMetrics.elidedText + suffix
    TextMetrics { id: suffixMetrics; font: label.font; text: label.suffix }
    TextMetrics {
        id: nameMetrics
        font: label.font
        text: label.nameText
        elide: Text.ElideRight
        // Elide only the name so the whole suffix stays next to it.
        elideWidth: Math.max(0, label.width - Math.ceil(suffixMetrics.advanceWidth))
    }
}
