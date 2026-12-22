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
    auto rankOrYear = [&](const QJsonValue &value) {
        if (value.isString())
            control(value.toString(), "text");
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
        rankOrYear(cmd["rememberedValue"]);
        selections("remembered", cmd["remembered"].toArray());
    } else {
        address("", "19190");
        selections("default", {"19×19"});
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
    rankOrYear(cmd["value"]);
    selections("setup", cmd["selected"].toArray());
    button("startRemote", "objectName");
    // Cold KataGo startup can take longer than a UI transition. Allow the
    // backend's 10-second GTP handshake to finish before checking the outcome.
    until([&] {
        return field("screen").toString() == "play" ||
               (!field("busy").toBool() && !field("note").toString().isEmpty());
    }, "remote setup did not finish", 11000);
    if (cmd["refusal"].toBool()) {
        const int size = expectedSize(cmd);
        const auto message = QString("The engine refused a %1×%1 board.").arg(size);
        if (field("screen").toString() != "remote" || !field("note").toString().startsWith(message))
            throw std::runtime_error("missing size refusal");
        auto *error = control("remoteError", "objectName");
        if (!error->property("text").toString().startsWith(message) ||
            error->property("truncated").toBool() ||
            error->mapToScene(error->boundingRect().bottomRight()).y() > view.height())
            throw std::runtime_error("size refusal is clipped or hidden");
        address(host, port);
        control("startRemote", "objectName");
        selections("refused", cmd["selected"].toArray());
        button("remoteBack", "objectName");
        screen("signin");
        return;
    }
    if (field("screen").toString() != "play")
        throw std::runtime_error("remote setup did not open a game");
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
