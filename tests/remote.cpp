#include "../host/Acceptance.h"
#include <QJsonArray>

void Acceptance::remoteSetup(const QJsonObject &cmd) {
    screen("signin");
    control("remoteGame", "objectName");
    save(view.grabWindow(), "signin");
    button("remoteGame", "objectName");
    screen("remote");
    auto *hostField = control("remoteHost", "objectName");
    auto *portField = control("remotePort", "objectName");
    auto address = [&](const QString &host, const QString &number) {
        if (hostField->property("text").toString() != host || portField->property("text").toString() != number)
            throw std::runtime_error("wrong remote address");
    };
    auto selections = [&](const QString &photo, const QJsonArray &labels) {
        const auto image = view.grabWindow();
        save(image, photo);
        for (const auto &label : labels) {
            auto *item = control(label.toString(), "label");
            if (!dark(image, item->mapToScene(QPointF(16, 16)).toPoint()))
                throw std::runtime_error(("not visibly selected: " + label.toString()).toStdString());
        }
    };
    const auto port = cmd["port"].toString();
    const QString host = "127.0.0.1";
    if (cmd.contains("remembered")) {
        address(host, port);
        selections("remembered", cmd["remembered"].toArray());
    } else {
        address("", "19190");
        save(view.grabWindow(), "default");
        button("remoteHost", "objectName");
        for (auto digit : host)
            QTest::keyClick(&view, digit.toLatin1());
        button("remotePort", "objectName");
        QTest::keySequence(&view, QKeySequence::SelectAll);
        for (auto digit : port)
            QTest::keyClick(&view, digit.toLatin1());
        address(host, port);
    }
    for (const auto &label : cmd["tap"].toArray())
        button(label.toString());
    if (cmd.contains("value"))
        control(cmd["value"].toString(), "text");
    selections("setup", cmd["selected"].toArray());
    button("startRemote", "objectName");
    screen("play");
    const auto mine = field("mine").toInt();
    const auto color = cmd["color"].toInt();
    const auto name = cmd["name"].toString();
    if (!field("remote").toBool() || !field("local").toBool() || field("online").toBool() ||
        !field("untimed").toBool() || (mine != 1 && mine != 2) || (color && mine != color) ||
        field(mine == 2 ? "black" : "white").toString() != name ||
        field(mine == 2 ? "white" : "black").toString() != "You" || find(root, "text", "--:--") ||
        !field("terms").toString().startsWith("AGA  /  Untimed  /  Komi 7.5"))
        throw std::runtime_error("wrong remote game, rules, clock or colors");
    control(name, "text");
    control("You", "text");
    if (mine == 1 && cmd["openingOnly"].toBool()) {
        const auto grid = geometry(expectedSize(cmd));
        tap(grid.point((grid.size - 4) * grid.size + 3)); // D4
        button("Play");
    }
}
