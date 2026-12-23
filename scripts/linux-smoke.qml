import QtQuick
import net.asivery.AppLoad 1.0

// Runs inside the emulator window, not the packaged application.
Timer {
    required property Item view
    interval: 100
    repeat: true
    running: true
    property bool sent: false
    property bool closing: false

    function awaitExit(): void {
        closing = true
        interval = 500 // Let QProcess report the child exit before Qt quits.
    }

    function find(item: Item, predicate: var): Item {
        if (predicate(item)) return item
        for (let i = 0; i < item.children.length; ++i) {
            const hit = find(item.children[i], predicate)
            if (hit) return hit
        }
        return null
    }

    function example(): void {
        if (!sent) {
            const label = find(view, item => item.text === "Send 'Hello'")
            if (!label) return
            const button = find(label.parent, item => item instanceof MouseArea) as MouseArea
            sent = true
            button.clicked(null)
            return
        }
        const reply = find(view, item => item.text === "Backend says: Backend responds to message Hello") as Text
        if (!reply) return
        console.log(reply.text)
        // This upstream example does not implement close or unloading.
        for (let i = 0; i < reply.parent.data.length; ++i) {
            const obj = reply.parent.data[i] as AppLoad
            if (obj) {
                obj.terminate()
                awaitExit()
                return
            }
        }
    }

    // The emulator loads the application root from a separate resource bundle.
    function goban(app: var): void {
        if (!app) return
        if (!sent && app.screen === "play") {
            sent = true
            console.log("Goban: play, sending pass")
            app.send({action: "pass"})
        } else if (sent && app.screen === "scoring") {
            console.log("Goban: scoring after both passes")
            app.close()
            awaitExit()
        }
    }

    onTriggered: {
        if (closing) {
            console.log("AppLoad smoke passed:", AppLoadEmuOnly.startApp)
            Qt.quit()
        } else if (view && AppLoadEmuOnly.startApp === "example") {
            example()
        } else if (view && AppLoadEmuOnly.startApp === "goban") {
            goban(find(view, item => item.objectName === "goban"))
        }
    }
}
