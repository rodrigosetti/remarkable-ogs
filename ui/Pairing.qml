import QtQuick

Column {
    id: pairing
    required property var details
    signal cancel()
    width: 1116; spacing: 32
    Text { text: 'Pair with your phone'; font.pixelSize: 72; font.bold: true }
    Rectangle { width: parent.width; height: 5; color: 'black' }
    Text {
        width: parent.width; font.pixelSize: 40; wrapMode: Text.Wrap
        text: 'Use the same trusted Wi-Fi. Scan with your camera and open rodrigosetti.github.io/remarkable-ogs/ on your phone.'
    }
    Canvas {
        id: qr
        anchors.horizontalCenter: parent.horizontalCenter
        width: 790; height: width
        readonly property string modules: pairing.details ? pairing.details.modules : ''
        onModulesChanged: requestPaint()
        onPaint: {
            const ctx = getContext('2d')
            ctx.fillStyle = 'white'
            ctx.fillRect(0, 0, width, height)
            if (!modules) return
            const n = Math.sqrt(modules.length)
            const step = Math.floor(width / (n + 8))
            const origin = Math.floor((width - step * n) / 2)
            ctx.fillStyle = 'black'
            for (let i = 0; i < modules.length; ++i) {
                if (modules[i] === '1')
                    ctx.fillRect(origin + (i % n) * step, origin + Math.floor(i / n) * step, step, step)
            }
        }
    }
    Text {
        width: parent.width; font.pixelSize: 36; wrapMode: Text.Wrap
        text: 'Match this address on your phone. Approve on online-go.com, then tap Return to Goban in the same tab.'
    }
    Text {
        width: parent.width; font.pixelSize: 48; font.bold: true; fontSizeMode: Text.Fit
        textFormat: Text.PlainText; text: pairing.details ? pairing.details.callback : ''
    }
    Text { text: 'Valid for 5 minutes. Keep this code private.'; font.pixelSize: 34 }
    Action { width: parent.width; label: 'Cancel pairing'; onClicked: pairing.cancel() }
}
