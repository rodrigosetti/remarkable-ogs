#include "../host/Acceptance.h"

void Acceptance::remoteSetup(const QString &port) {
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
    const bool white = side == "white";
    const QString host = "127.0.0.1";
    if (white) {
        // Second launch, same isolated settings, no edits.
        address(host, port);
        save(view.grabWindow(), "remembered");
        button("chooseWhite", "objectName");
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
        button("rankDown", "objectName");
        control("1k", "text");
        save(view.grabWindow(), "rank");
        button("rankUp", "objectName");
        address(host, port);
    }
    control("Server", "text");
    save(view.grabWindow(), "setup");
    button("startRemote", "objectName");
    screen("play");
    if (!field("remote").toBool() || !field("local").toBool() || field("online").toBool() ||
        !field("untimed").toBool() || field("mine").toInt() != (white ? 2 : 1) ||
        field(white ? "black" : "white").toString() != "KataGo" ||
        field(white ? "white" : "black").toString() != "You" || find(root, "text", "--:--"))
        throw std::runtime_error("wrong remote game, clock or colors");
    control("KataGo", "text");
    control("You", "text");
}
