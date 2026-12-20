#pragma once
#include <QElapsedTimer>
#include <QFile>
#include <QJSValue>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSet>
#include <QQuickItem>
#include <QQuickView>
#include <QTest>
#include <stdexcept>

// Read QML labels for synchronization; inspect rendered pixels for the board.
class Acceptance {
    QQuickView &view;
    QQuickItem *root;
    QString side, directory;
    int ply = 0;

    QJSValue field(const char *key) const {
        return root->property("session").value<QJSValue>().property(key);
    }
    template <class Predicate> void until(Predicate ready, const char *message) {
        QElapsedTimer timer;
        timer.start();
        while (!ready()) {
            if (timer.elapsed() > 4000)
                throw std::runtime_error(message);
            QTest::qWait(1);
        }
    }
    void screen(QString expected) {
        until([&] { return field("screen").toString() == expected; }, "wrong screen");
    }
    QQuickItem *find(QQuickItem *item, const char *key, const QString &text) {
        if (!item->isVisible() || !item->isEnabled() || item->opacity() == 0)
            return nullptr;
        if (item->property(key).toString() == text && item->width() > 0 && item->height() > 0)
            return item;
        for (auto *child : item->childItems())
            if (auto *match = find(child, key, text))
                return match;
        return nullptr;
    }
    void tap(QPoint point) {
        QTest::mouseClick(&view, Qt::LeftButton, Qt::NoModifier, point);
    }
    QQuickItem *control(const QString &value, const char *key) {
        QQuickItem *item = nullptr;
        until([&] { return (item = find(root, key, value)) != nullptr; },
              qPrintable("missing or disabled: " + value));
        return item;
    }
    void button(const QString &value, const char *key = "label") {
        auto *item = control(value, key);
        tap(item->mapToScene(item->boundingRect().center()).toPoint());
    }
    static QPoint point(int i) { return {54 + 72 * (i % 19), 288 + 72 * (i / 19)}; }
    static bool dark(const QImage &image, QPoint p) { return qGray(image.pixel(p)) < 128; }
    static int stone(const QImage &image, int i) {
        const auto p = point(i);
        // Radius 23 is solid; radius 32 crosses the white stone's black rim.
        // Both samples miss grid lines, star points and last-move markers.
        return dark(image, p + QPoint(20, 12)) ? 1 : dark(image, p + QPoint(24, 21)) ? 2 : 0;
    }
    static int territory(const QImage &image, int i) {
        // Sample inside the square corners, off the grid and beyond star points.
        const auto p = point(i);
        if (!dark(image, p + QPoint(12, 7)) || !dark(image, p - QPoint(7, 12)))
            return 0;
        return dark(image, p) ? 1 : 2;
    }
    static void checkCross(const QImage &image, int i, int stoneColor) {
        // The diagonals extend beyond the 14 px half-width of a territory
        // square. Both pixels are clear on empty points, including stars.
        for (int dx : {-15, 15}) {
            if (dark(image, point(i) + QPoint(dx, 15)) != (stoneColor == 2))
                throw std::runtime_error(stoneColor ? "missing dead-stone cross" : "cross on empty point");
        }
    }
    void scoreBoard(const QImage &image, const QJsonObject &cmd) {
        const auto cells = cmd["board"].toString();
        auto indices = [](const QString &text) {
            QSet<int> result;
            for (int i = 0; i < text.size(); i += 2)
                result.insert(text[i].unicode() - 'a' + 19 * (text[i + 1].unicode() - 'a'));
            return result;
        };
        const auto marked = indices(cmd["stones"].toString());
        const auto black = indices(cmd["black"].toString());
        const auto white = indices(cmd["white"].toString());
        int counts[3] = {};
        for (int i = 0; i < 361; ++i) {
            if (stone(image, i) != cells[i].digitValue())
                throw std::runtime_error("scoring stones disagree with GNU Go");
            if (cells[i] != '0') {
                if (marked.contains(i))
                    checkCross(image, i, cells[i].digitValue());
            } else {
                checkCross(image, i, 0);
                const int owner = territory(image, i);
                ++counts[owner];
                if (cmd.contains("black") && owner != (black.contains(i) ? 1 : white.contains(i) ? 2 : 0))
                    throw std::runtime_error("territory disagrees with expected scoring positions");
            }
        }
        if (cmd["both"].toBool() && (!counts[1] || !counts[2]))
            throw std::runtime_error("self-play missing filled or outlined territory");
        for (const char *name : {"blackTotal", "whiteTotal"}) {
            const auto text = control(name, "objectName")->property("text").toString();
            if (cmd.contains(name) && text != cmd[name].toString())
                throw std::runtime_error("wrong score total");
        }
    }
    void save(const QImage &image, const QString &name) {
        if (!image.save(directory + "/" + side + "-" + name + ".png"))
            throw std::runtime_error("cannot save screenshot");
    }
    void board(const QJsonObject &cmd) {
        ply = cmd["ply"].toInt();
        const bool mine = cmd["mine"].toBool();
        const bool pending = cmd["pending"].toBool();
        const bool disconnected = cmd["disconnected"].toBool();
        until([&] {
            return field("screen").toString() == "play" && field("moveNo").toInt() == ply &&
                   field("canAct").toBool() == !(pending || disconnected) && !field("undo").isObject() &&
                   field("disconnected").toBool() == disconnected && field("busy").toBool() == pending &&
                   field("canPlay").toBool() == mine;
        }, "move count, pending state or playable side");
        const auto expected = cmd["stones"].toString();
        const auto image = view.grabWindow();
        if (expected.size() != 361 || image.size() != QSize(1404, 1872))
            throw std::runtime_error("board or screenshot dimensions");
        for (int i = 0; i < 361; ++i) {
            const int color = stone(image, i);
            if (expected[i].digitValue() != color ||
                (color && dark(image, point(i)) != ((color == 1) != (i == cmd["last"].toInt())))) {
                qWarning("intersection (%d,%d): expected %d, rendered %d, last=%d", i % 19, i / 19,
                         expected[i].digitValue(), color, cmd["last"].toInt());
                throw std::runtime_error("board pixels or last-move marker disagree with GNU Go");
            }
        }
        if (!ply && !field("remote").toBool()) {
            for (const char *key : {"black", "white"}) {
                auto digits = root->property(key).value<QJSValue>().property("text").toString();
                if (digits == "--:--" || !find(root, "text", digits))
                    throw std::runtime_error("missing clock digits");
            }
            if (!find(root, "text", "Black") || !find(root, "text", "White"))
                throw std::runtime_error("player labels missing");
        }
        if (cmd.contains("photo"))
            save(image, cmd["photo"].toString());
    }
    void offline();
    void remoteSetup(const QString &port);
    // Controllers supply independent GTP observations, never UI state to install.
    void dispatch(const QJsonObject &cmd) {
        const auto action = cmd["action"].toString();
        if (action == "resign") {
            button("Resign");
            save(view.grabWindow(), "confirm");
            button("Confirm resignation");
        } else if (action == "reconnect") {
            control("Reconnect", "label");
            board(cmd);
            button("Leave game");
            control("Confirm leave", "label");
            button("Cancel");
            button("Reconnect");
        } else if (action == "remote") {
            remoteSetup(cmd["port"].toString());
        } else if (action == "join") {
            screen("signin");
            button("Sign in with OGS");
            screen("lobby");
            // The active-game message inserts Resume into a Column. Finish
            // that layout before mapping the button to a screen coordinate.
            control("Resume #42", "label");
            view.grabWindow();
            button("Resume #42");
            until([&] { return field("busy").toBool(); }, "join was not submitted");
        } else if (action == "board") {
            board(cmd);
        } else if (action == "button") {
            button(cmd["label"].toString());
        } else if (action == "undo") {
            const bool mine = cmd["mine"].toBool();
            const int count = cmd["count"].toInt();
            const auto prompt = QString("%1 %2 %3. This does not pause the clock.")
                                    .arg(mine ? "You asked to undo" : "Opponent asks to undo")
                                    .arg(count).arg(count == 1 ? "move" : "moves");
            until([&] { return find(root, "text", prompt) != nullptr; }, "missing undo prompt");
            if (!!find(root, "label", "Withdraw request") != mine ||
                !!find(root, "label", "Accept undo") == mine ||
                !!find(root, "label", "Decline undo") == mine || field("canPlay").toBool())
                throw std::runtime_error("incorrect undo controls");
            save(view.grabWindow(), count == 1 ? "undo" : "undo-pair");
        } else if (action == "move") {
            const int index = cmd["point"].toInt();
            if (index == -1) {
                button("Pass");
                return;
            }
            tap(point(index));
            if (root->property("preview").toInt() != index)
                throw std::runtime_error("preview did not land on target");
            button("Play");
        } else if (action == "accept") {
            screen("scoring");
            until([&] { return field("proposal").toString() == cmd["stones"].toString(); },
                  "wrong scoring proposal");
            const auto image = view.grabWindow();
            scoreBoard(image, cmd);
            save(image, "scoring");
            button("Accept score");
        } else if (action == "finish") {
            screen("result");
            if (!find(root, "text", cmd["result"].toString()))
                throw std::runtime_error("wrong visible winner or result");
            const auto image = view.grabWindow();
            if (cmd.contains("board"))
                scoreBoard(image, cmd);
            else if (find(root, "objectName", "blackTotal"))
                throw std::runtime_error("score after resignation");
            save(image, "result");
            button("Lobby");
            if (cmd["remote"].toBool()) {
                screen("signin");
                control("remoteGame", "objectName");
            } else {
                screen("lobby");
                if (!find(root, "label", "Select rated play"))
                    throw std::runtime_error("lobby did not restore controls");
            }
            save(view.grabWindow(), "lobby");
        } else {
            throw std::runtime_error("unknown acceptance command");
        }
    }

  public:
    explicit Acceptance(QQuickView &window)
        : view(window), root(view.rootObject()), side(qEnvironmentVariable("GOBAN_TEST_PLAYER")),
          directory(qEnvironmentVariable("GOBAN_TEST_DIR")) {}
    int run(bool offlineGame) {
        try {
            if (offlineGame) {
                offline();
                return 0;
            }
            QFile input;
            input.open(stdin, QIODevice::ReadOnly | QIODevice::Unbuffered);
            while (true) {
                const auto line = input.readLine();
                if (line.isEmpty())
                    return 1;
                const auto cmd = QJsonDocument::fromJson(line).object();
                if (cmd["action"] == "quit")
                    return 0;
                dispatch(cmd);
                QCoreApplication::processEvents();
                puts("ok");
                fflush(stdout);
            }
        } catch (const std::exception &e) {
            qWarning() << side << "ply" << ply << e.what() << field("screen").toString()
                       << field("note").toString();
            save(view.grabWindow(), "failure");
            return 1;
        }
    }
};
