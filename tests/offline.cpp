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
    const bool white = side == "white";
    const int size = qEnvironmentVariableIntValue("GOBAN_TEST_SIZE");
    const int savedSize = qEnvironmentVariableIntValue("GOBAN_TEST_SAVED_SIZE");
    const int savedLevel = qEnvironmentVariableIntValue("GOBAN_TEST_SAVED_LEVEL");
    side.prepend(QString::number(size) + "-");
    auto sizeLabel = [](int n) { return QString("%1×%1").arg(n); };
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
    auto selection = [&](int expected, const QString &name) {
        const auto image = photo(name);
        for (int n : {9, 13, 19}) {
            auto *choice = control(sizeLabel(n), "label");
            check(dark(image, choice->mapToScene(QPointF(12, 12)).toPoint()) == (n == expected),
                  "wrong highlighted board size");
        }
    };
    signin();
    photo("signin");
    button("offlineGame", "objectName");
    screen("offline");
    level(savedLevel);
    selection(savedSize, "saved");
    if (!white) {
        const int uncommitted = savedSize == 19 ? 9 : 19;
        button(sizeLabel(uncommitted));
        selection(uncommitted, "uncommitted");
        button("offlineBack", "objectName");
        signin();
        // Positioners lay out the restored controls on the next rendered frame.
        photo("back");
        button("offlineGame", "objectName");
        screen("offline");
        level(savedLevel);
        selection(savedSize, "reopened");
    }
    if (savedLevel == 3) {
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
    if (size != savedSize)
        button(sizeLabel(size));
    selection(size, "selected");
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
        const auto grid = geometry(size);
        check(dark(image, grid.point(0, 36, 0)), "missing board grid");
        QByteArray cells(grid.count(), '0');
        int markers = 0;
        for (int i = 0; i < grid.count(); ++i) {
            const int color = grid.stone(image, i);
            cells[i] += color;
            if (lastColor && color && dark(image, grid.point(i)) != (color == 1)) {
                check(color == lastColor, "wrong last-move marker color");
                ++markers;
            }
        }
        check(!lastColor || markers == 1, "expected one last-move marker");
        return cells;
    };
    auto noPassNotice = [&] {
        check(!control("gameHeader", "objectName")->property("text").toString().contains("OPPONENT PASSED"),
              "unexpected opponent pass notice");
    };
    ready(white ? 1 : 0);
    noPassNotice();
    const QString engine = "GNU Go · Level 0";
    check(field("local").toBool() && !field("online").toBool() && field("untimed").toBool() &&
              field("mine").toInt() == (white ? 2 : 1) &&
              field(white ? "black" : "white").toString() == engine &&
              field(white ? "white" : "black").toString() == "You",
          "wrong offline game, level or colors");
    control(engine, "text");
    control("You", "text");
    control("Chinese  /  Untimed  /  Komi 7.5", "text");
    check(!find(root, "text", "--:--"), "clock placeholder in untimed game");
    until([&] { return root->property("paints").toInt() > 0; }, "board never painted");
    const auto opening = position("opening", white ? 1 : 0);
    check(opening.count('1') == int(white) && opening.count('0') == size * size - int(white),
          "wrong opening position");
    // Play in the lower half unless the engine already opened there.
    int point = (size - 4) * size + size - 4;
    if (white && opening.indexOf('1') / size >= size / 2)
        point = 3 * size + 3;
    auto play = [&] {
        dispatch({{"action", "move"}, {"point", point}, {"size", size}});
        ready(int(white) + 2);
    };
    play();
    noPassNotice();
    const auto reply = position("reply", white ? 1 : 2);
    check(reply[point] == (white ? '2' : '1') &&
              reply.count('1') == 1 + int(white) && reply.count('2') == 1,
          "missing human stone or GNU Go reply");
    button("Undo");
    ready(int(white));
    check(position("restored", white ? 1 : 0) == opening, "undo did not restore the opening");
    noPassNotice();
    play();
    if (white) {
        button("Resign");
        photo("confirm");
        button("Confirm resignation");
    } else {
        // Only the engine adds stones now. Its last move must be a pass; it can
        // capture Black's lone stone, so don't rely on Black surviving to scoring.
        auto passToScoring = [&] {
            while (field("screen").toString() == "play" && ply < 2 * (size * size + 2)) {
                dispatch({{"action", "move"}, {"point", -1}});
                ready(ply + 2);
            }
            screen("scoring");
            noPassNotice();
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
        const auto grid = geometry(size);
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

void Acceptance::offlineSwitch(const QJsonObject &cmd) {
    const int size = expectedSize(cmd);
    const auto name = cmd["photo"].toString();
    const auto sizeLabel = QString("%1×%1").arg(size);
    screen("signin");
    button("offlineGame", "objectName");
    screen("offline");
    check(control("offlineLevel", "objectName")->property("text").toString() == "0",
          "legacy GNU Go level lost");
    selectedSize(cmd["saved"].toInt());
    button(sizeLabel);
    button("startOffline", "objectName");
    screen("play");
    control("GNU Go · Level 0", "text");
    control("Chinese  /  Untimed  /  Komi 7.5", "text");

    const int corner = size * size - 1;
    const bool tapPlay = cmd["tapPlay"].toBool();
    const QJsonArray hidden = {"Play", "Cancel"};
    const auto gesture = [&](const char *phase, int point, int preview = -1) {
        dispatch({{"action", "gesture"}, {"size", size}, {"phase", phase}, {"point", point},
                  {"preview", preview}, {"absentLabels", hidden}});
    };
    QString cells(size * size, '0');
    board({{"size", size}, {"ply", 0}, {"mine", true}, {"stones", cells}, {"photo", name}});
    if (tapPlay) {
        gesture("press", 0, 0);
        gesture("release", -1);
        board({{"size", size}, {"ply", 0}, {"mine", true}, {"stones", cells}});
        gesture("press", 0, 0);
        gesture("drag", corner, corner);
        gesture("release", corner);
    } else {
        dispatch({{"action", "move"}, {"size", size}, {"point", corner}});
    }
    until([&] { return field("moveNo").toInt() == 2 && field("canPlay").toBool(); },
          "missing GNU Go reply after the corner tap");
    const auto grid = geometry(size);
    const auto image = view.grabWindow();
    int reply = -1;
    for (int i = 0; i < grid.count(); ++i) {
        if (grid.stone(image, i) == 2) {
            check(reply == -1, "extra white stone after the mode switch");
            reply = i;
        }
    }
    check(reply >= 0 && reply != corner, "missing white stone after the mode switch");
    cells[corner] = '1';
    cells[reply] = '2';
    board({{"size", size}, {"ply", 2}, {"mine", true}, {"stones", cells}, {"last", reply}});
    const int empty = reply == 0 ? 1 : 0;
    if (tapPlay) {
        gesture("tap", corner); // Occupied.
        button("Resign");
        control("Confirm resignation", "label");
        gesture("tap", empty); // The confirmation locks the board.
        button("Keep playing");
        board({{"size", size}, {"ply", 2}, {"mine", true}, {"stones", cells}, {"last", reply}});
    } else {
        tap(grid.point(empty));
        check(root->property("preview").toInt() == empty, "wrong preview after switching to GNU Go");
    }
    button("Resign");
    button("Confirm resignation");
    screen("result");
    control("White wins · Resignation", "text");
    button("Lobby");
    screen("signin");
}
