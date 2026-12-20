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
        text: 'Use the same trusted Wi-Fi on both devices. Scan with your camera and approve Goban on online-go.com.'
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
        text: 'First time or new address? Add this exact redirect URI to your Goban application on OGS before scanning:'
    }
    Text {
        width: parent.width; font.pixelSize: 48; font.bold: true; fontSizeMode: Text.Fit
        textFormat: Text.PlainText; text: pairing.details ? pairing.details.callback : ''
    }
    Text { text: 'Valid for 5 minutes. Keep this code private.'; font.pixelSize: 34 }
    Action { width: parent.width; label: 'Cancel pairing'; onClicked: pairing.cancel() }
}
