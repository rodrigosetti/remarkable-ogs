#include "../host/Acceptance.h"

static void check(bool ok, const char *message) {
    if (!ok)
        throw std::runtime_error(message);
}

// A matching QML string alone can still be clipped, hidden or painted white on white.
static void visibleText(const QImage &image, QQuickItem *text) {
    const QRect rect = text->mapRectToScene(text->boundingRect()).toAlignedRect();
    check(image.rect().contains(rect) && !text->property("truncated").toBool(), "clipped text");
    const bool background = qGray(image.pixel(rect.topLeft())) < 128;
    for (int y = rect.top(); y <= rect.bottom(); ++y)
        for (int x = rect.left(); x <= rect.right(); ++x)
            if ((qGray(image.pixel(x, y)) < 128) != background)
                return;
    throw std::runtime_error("blank text");
}

void Acceptance::offline() {
    const bool white = side == "white"; // Fresh host and backend, same settings directory.
    auto photo = [&](const QString &name) {
        auto image = view.grabWindow();
        check(image.size() == QSize(1404, 1872), "screenshot dimensions");
        save(image, name);
        return image;
    };
    auto signin = [&] {
        screen("signin");
        control("offlineGame", "objectName");
        check(!field("busy").toBool() && !field("local").toBool(), "not signed out");
    };
    auto level = [&](int expected, const QString &name = {}) {
        auto *digits = control("offlineLevel", "objectName");
        check(digits->property("text").toString() == QString::number(expected), "wrong level");
        if (!name.isEmpty())
            visibleText(photo(name), digits);
    };
    signin();
    photo("signin");
    button("offlineGame", "objectName");
    screen("offline");
    if (white) {
        level(0, "remembered");
    } else {
        level(3, "default");
        button("offlineBack", "objectName");
        signin();
        // Positioners lay out the restored controls on the next rendered frame.
        photo("back");
        button("offlineGame", "objectName");
        screen("offline");
        level(3, "reopened");
        for (int n = 4; n <= 10; ++n) {
            button("levelUp", "objectName");
            level(n);
        }
        level(10, "maximum");
        for (int n = 9; n >= 0; --n) {
            button("levelDown", "objectName");
            level(n);
        }
    }
    button("chooseWhite", "objectName");
    if (!white)
        button("chooseBlack", "objectName");
    level(0, "setup");
    button("startOffline", "objectName");

    auto ready = [&](int moves) {
        ply = moves;
        until([&] {
            return field("moveNo").toInt() == ply && field("canAct").toBool() &&
                   (field("screen").toString() == "scoring" || field("canPlay").toBool());
        }, "waiting for GNU Go and the human turn");
    };
    auto position = [&](const QString &name, int lastColor) {
        const auto image = photo(name);
        const auto grid = geometry();
        check(dark(image, grid.point(0, 36, 0)), "missing board grid");
        QByteArray cells(grid.count(), '0');
        for (int i = 0; i < grid.count(); ++i) {
            const int color = grid.stone(image, i);
            cells[i] += color;
            if (lastColor && color)
                check(dark(image, grid.point(i)) == ((color == 1) != (color == lastColor)),
                      "wrong last-move marker");
        }
        return cells;
    };
    ready(white ? 1 : 0);
    const QString engine = "GNU Go · Level 0";
    check(field("local").toBool() && !field("online").toBool() && field("untimed").toBool() &&
              field("mine").toInt() == (white ? 2 : 1) &&
              field(white ? "black" : "white").toString() == engine &&
              field(white ? "white" : "black").toString() == "You",
          "wrong offline game, level or colors");
    control(engine, "text");
    control("You", "text");
    check(!find(root, "text", "--:--"), "clock placeholder in untimed game");
    until([&] { return root->property("paints").toInt() > 0; }, "board never painted");
    const auto opening = position("opening", white ? 1 : 0);
    if (white) {
        check(opening.count('1') == 1 && !opening.contains('2'), "missing GNU Go opening");
        button("Resign");
        photo("confirm");
        button("Confirm resignation");
    } else {
        check(opening.count('0') == 361, "nonempty initial board");
        auto play = [&] {
            dispatch({{"action", "move"}, {"point", 60}});
            ready(2);
        };
        play();
        const auto reply = position("reply", 2);
        check(reply[60] == '1' && reply.count('1') == 1 && reply.count('2') == 1,
              "missing human stone or GNU Go reply");
        button("Undo");
        ready(0);
        check(position("restored", 0) == opening, "undo did not remove both stones");
        play();
        // Only the engine adds stones now. Its last move must be a pass; it can
        // capture Black's lone stone, so don't rely on Black surviving to scoring.
        auto passToScoring = [&] {
            while (field("screen").toString() == "play" && ply < 726) {
                button("Pass");
                ready(ply + 2);
            }
            screen("scoring");
        };
        passToScoring();
        const auto cells = position("scoring", 0);
        auto *total = control("whiteTotal", "objectName");
        auto points = [&] { return total->property("text").toString().toDouble(); };
        const auto before = points();
        const auto counted = view.grabWindow();
        visibleText(counted, total);
        visibleText(counted, control("blackTotal", "objectName"));
        const int group = cells.indexOf('2');
        const auto grid = geometry();
        int empty = 0;
        while (empty < grid.count() && (cells[empty] != '0' || grid.territory(counted, empty) != 2))
            ++empty;
        check(group >= 0 && empty < grid.count() && cells.count('2') == ply / 2 - 1,
              "expected consecutive passes after GNU Go replies");
        auto toggle = [&](int i) {
            const auto before = field("proposal").toString();
            tap(grid.point(i));
            until([&] { return field("proposal").toString() != before; }, "scoring mark not toggled");
        };
        const auto proposal = field("proposal").toString();
        toggle(empty);
        check(points() == before - 1, "excluding territory did not reduce White's total");
        toggle(group);
        const auto marked = photo("marked");
        grid.checkCross(marked, group, 2, true);
        grid.checkCross(marked, empty, 0, false);
        check(!grid.territory(marked, empty), "excluded intersection still shows territory");
        toggle(empty);
        toggle(group);
        check(field("proposal").toString() == proposal, "original score proposal not restored");
        check(points() == before, "restoring dead groups did not restore the total");
        toggle(empty);
        button("Reject & resume");
        screen("play");
        check(field("canPlay").toBool() && field("proposal").toString().isEmpty() &&
                  position("resumed", 0) == cells,
              "resuming changed the position or retained scoring marks");
        check(!grid.territory(view.grabWindow(), empty) && !find(root, "objectName", "whiteTotal"),
              "resuming retained territory or score");
        passToScoring();
        button("Accept score");
    }
    screen("result");
    const auto result = field("result").toString();
    const auto end = photo("result");
    if (white) {
        check(result == "Black wins · Resignation" && !find(root, "objectName", "blackTotal"),
              "resignation showed an area score or wrong winner");
    } else {
        const auto blackPoints = control("blackTotal", "objectName")->property("text").toString().toDouble();
        const auto whitePoints = control("whiteTotal", "objectName")->property("text").toString().toDouble();
        check(result == "White wins · " + QString::number(whitePoints - blackPoints) + " points",
              "margin disagrees with totals");
        visibleText(end, control("whiteTotal", "objectName"));
    }
    visibleText(end, control(result, "text"));
    button("Lobby");
    signin();
    photo("lobby");
    qInfo() << side << "ply" << ply << result;
}
