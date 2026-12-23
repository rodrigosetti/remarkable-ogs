import QtQuick

// The clock and score are independent JSON messages. Their optional fields
// are dynamic; expose only typed display values to the two player panels.
QtObject {
    required property int side
    required property var clock
    required property var score

    readonly property string fontFamily: Qt.platform.os === 'osx' ? 'Menlo' : 'monospace'
    readonly property string time: clock.text
    readonly property bool overtime: clock.overtime
    readonly property double periods: clock.periods ?? 0
    readonly property double movesLeft: clock.moves_left ?? 0

    readonly property bool scored: !!score
    readonly property bool japanese: !!score && score.japanese
    readonly property bool adjusted: !!score && (score.rows[0].handicap !== 0 || score.rows[1].handicap !== 0)
    readonly property var entry: score ? score.rows[side - 1] : null
    readonly property string territory: entry?.territory ?? '—'
    readonly property string added: entry?.added ?? '—'
    readonly property string subtotal: entry?.territory == null || entry.added == null ? '—' : entry.territory + entry.added
    readonly property string handicap: entry?.handicap ?? '—'
    readonly property string komi: entry?.komi ?? '—'
    readonly property string total: entry?.total ?? '—'
}
