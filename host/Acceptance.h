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
        // A just-shown Column may still have its previous screen's geometry.
        for (auto *parent = item->parentItem(); parent; parent = parent->parentItem())
            parent->ensurePolished();
        tap(item->mapToScene(item->boundingRect().center()).toPoint());
    }
    static bool dark(const QImage &image, QPoint p) { return qGray(image.pixel(p)) < 128; }
    void selectedSize(int size) {
        const auto image = view.grabWindow();
        for (int n : {9, 13, 19}) {
            auto *choice = control(QString("%1×%1").arg(n), "label");
            if (dark(image, choice->mapToScene(QPointF(16, 16)).toPoint()) != (n == size))
                throw std::runtime_error("wrong remembered board size");
        }
    }
    struct Geometry {
        QQuickItem *item;
        int size;
        qreal inset, pitch;

        int count() const { return size * size; }
        QPoint point(int i, qreal dx = 0, qreal dy = 0) const {
            if (i < 0 || i >= count())
                throw std::runtime_error("intersection outside board");
            // Offsets use the same 72 px reference pitch as Stone.qml.
            return item->mapToScene({inset + pitch * (i % size + dx / 72),
                                     inset + pitch * (i / size + dy / 72)}).toPoint();
        }
        int stone(const QImage &image, int i) const {
            // Radius 23 is solid; radius 32 crosses the white stone's black rim.
            // Both samples miss grid lines, stars, last-move dots and crosses.
            return dark(image, point(i, 20, 12)) ? 1 : dark(image, point(i, 24, 21)) ? 2 : 0;
        }
        int territory(const QImage &image, int i) const {
            // Sample inside the square corners, off the grid and beyond stars.
            if (!dark(image, point(i, 12, 7)) || !dark(image, point(i, -7, -12)))
                return 0;
            return dark(image, point(i)) ? 1 : 2;
        }
        void checkCross(const QImage &image, int i, int color, bool dead) const {
            // Beyond the territory square, inside either stone, on both diagonals.
            const bool ink = color == 1 ? !dead : color == 2 && dead;
            for (int dx : {-15, 15}) {
                if (dark(image, point(i, dx, 15)) != ink)
                    throw std::runtime_error(dead ? "missing dead-stone cross" : "unexpected dead-stone cross");
            }
        }
        QSet<int> indices(const QString &text) const {
            QSet<int> result;
            if (text.size() % 2)
                throw std::runtime_error("incomplete OGS coordinate");
            for (int i = 0; i < text.size(); i += 2) {
                const int x = text[i].unicode() - 'a', y = text[i + 1].unicode() - 'a';
                if (x < 0 || x >= size || y < 0 || y >= size)
                    throw std::runtime_error("OGS coordinate outside board");
                result.insert(y * size + x);
            }
            return result;
        }
        void checkDimensions(const QImage &image, const QString &cells) const {
            if (cells.size() != count() || image.size() != QSize(1404, 1872))
                throw std::runtime_error("board or screenshot dimensions");
        }
    };
    Geometry geometry(int size = 19) const {
        auto *item = root->findChild<QQuickItem *>("board");
        if ((size != 9 && size != 13 && size != 19) || !item || item->property("size").toInt() != size)
            throw std::runtime_error("unexpected rendered board size");
        const auto bounds = item->mapRectToScene(item->boundingRect());
        if (bounds != QRectF(0, 234, 1404, 1404) || bounds.bottom() > view.height())
            throw std::runtime_error("board is not full-width within the tablet viewport");
        // Derive the expected grid from the viewport and requested size, not from QML's hit mapping.
        const auto pitch = bounds.width() / (size + 0.5);
        return {item, size, 0.75 * pitch, pitch};
    }
    static int expectedSize(const QJsonObject &cmd) {
        return cmd.contains("size") ? cmd["size"].toInt() : 19;
    }
    void scoreBoard(const QImage &image, const QJsonObject &cmd) {
        const auto grid = geometry(expectedSize(cmd));
        const auto cells = cmd["board"].toString();
        grid.checkDimensions(image, cells);
        const auto marked = grid.indices(cmd["stones"].toString());
        const auto black = grid.indices(cmd["black"].toString());
        const auto white = grid.indices(cmd["white"].toString());
        int counts[3] = {};
        for (int i = 0; i < grid.count(); ++i) {
            const int color = grid.stone(image, i);
            if (color != cells[i].digitValue())
                throw std::runtime_error("scoring stones disagree with GNU Go");
            const bool dead = marked.contains(i);
            if (dead && !color)
                throw std::runtime_error("dead-stone proposal marks an empty intersection");
            grid.checkCross(image, i, color, dead);
            if (!color) {
                const int owner = grid.territory(image, i);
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
        const auto grid = geometry(expectedSize(cmd));
        const auto expected = cmd["stones"].toString();
        until([&] { return grid.item->property("paints").toInt() > 0; }, "board never painted");
        const auto image = view.grabWindow();
        grid.checkDimensions(image, expected);
        if (!dark(image, grid.point(0, 36, 0)) ||
            !dark(image, grid.point(grid.count() - 1, 0, -36)))
            throw std::runtime_error("missing board grid at viewport corners");
        const int last = cmd["last"].toInt(-1);
        if (last < -1 || last >= grid.count() || (last >= 0 && expected[last] == '0'))
            throw std::runtime_error("last move is not on a stone");
        if (root->property("preview").toInt() != -1 || grid.item->property("last").toInt() != last)
            throw std::runtime_error("stale preview or last move");
        for (int i = 0; i < grid.count(); ++i) {
            const int color = grid.stone(image, i);
            if (expected[i].digitValue() != color ||
                (color && dark(image, grid.point(i)) != ((color == 1) != (i == last)))) {
                qWarning("intersection (%d,%d): expected %d, rendered %d, last=%d", i % grid.size, i / grid.size,
                         expected[i].digitValue(), color, last);
                throw std::runtime_error("board pixels or last-move marker disagree with GNU Go");
            }
            if (!color && grid.territory(image, i))
                throw std::runtime_error("territory shown during play");
            grid.checkCross(image, i, color, false);
        }
        if (!ply && !field("local").toBool() && !field("remote").toBool()) {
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
    void offlineSwitch(const QJsonObject &cmd);
    void remoteSetup(const QJsonObject &cmd);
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
            remoteSetup(cmd);
        } else if (action == "offline-switch") {
            offlineSwitch(cmd);
        } else if (action == "lobby") {
            screen("lobby");
            control("Correspondence", "label");
            save(view.grabWindow(), "lobby");
            button("Play live");
            screen("live");
            control("Find rated game", "label");
            selectedSize(cmd["selected"].toInt());
            button("Back");
            screen("lobby");
        } else if (action == "home") {
            button("Back to main lobby");
            screen("signin");
            control("Sign in with OGS", "label");
            control("Offline game", "label");
            control("Remote engine", "label");
            save(view.grabWindow(), "home");
            const bool remote = cmd["remote"].toBool();
            button(remote ? "Remote engine" : "Offline game");
            screen(remote ? "remote" : "offline");
            view.grabWindow();
            button("Back");
            screen("signin");
            view.grabWindow();
        } else if (action == "find") {
            button("Play live");
            screen("live");
            control("Find rated game", "label");
            view.grabWindow();
            button(cmd["choice"].toString());
            auto *terms = control("matchTerms", "objectName");
            if (terms->property("text").toString() != cmd["terms"].toString())
                throw std::runtime_error("wrong live Quick Match terms");
            save(view.grabWindow(), "rated");
            button("Find rated game");
        } else if (action == "queue") {
            screen("queue");
            control("Rated search   ·   " + cmd["choice"].toString(), "text");
            control("Cancel search", "label");
            save(view.grabWindow(), "search");
            button("Cancel search");
        } else if (action == "resume") {
            screen("lobby");
            button("Play live");
            screen("live");
            control("Resume", "text");
            if (find(root, "label", "Find rated game"))
                throw std::runtime_error("search offered alongside live game");
            save(view.grabWindow(), "resume");
            button(cmd["opponent"].toString(), "text");
            until([&] { return field("busy").toBool(); }, "resume was not submitted");
        } else if (action == "inspect") {
            if (cmd.contains("text"))
                control(cmd["text"].toString(), "text");
            if (cmd.contains("label"))
                control(cmd["label"].toString(), "label");
            if (cmd.contains("photo"))
                save(view.grabWindow(), cmd["photo"].toString());
        } else if (action == "open") {
            screen("correspondence");
            button(cmd["opponent"].toString(), "text");
            until([&] { return field("busy").toBool(); }, "open was not submitted");
        } else if (action == "pending") {
            until([&] { return field("pending").toBool(); }, "submission not pending");
            auto *back = root->findChild<QQuickItem *>("backToGames");
            if (!back || !back->isVisible() || back->isEnabled())
                throw std::runtime_error("Back not locked during submission");
            tap(back->mapToScene(back->boundingRect().center()).toPoint());
            save(view.grabWindow(), "pending");
        } else if (action == "back") {
            button("Back to games");
            screen("correspondence");
            if (root->property("preview").toInt() != -1 || root->property("confirming").value<QJSValue>().isObject()
                || root->property("undo").value<QJSValue>().isObject() || geometry(expectedSize(cmd)).item->property("counted").toBool())
                throw std::runtime_error("board state survived Back");
            for (const char *key : {"black", "white"})
                if (root->property(key).value<QJSValue>().property("text").toString() != "--:--")
                    throw std::runtime_error("clock survived Back");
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
        } else if (action == "move" || action == "preview") {
            const int index = cmd["point"].toInt();
            if (index == -1) {
                button("Pass");
                button("Confirm pass");
                return;
            }
            tap(geometry(expectedSize(cmd)).point(index));
            if (root->property("preview").toInt() != index)
                throw std::runtime_error("preview did not land on target");
            if (action == "preview")
                save(view.grabWindow(), "preview");
            else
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
                control("Play live", "label");
                control("Correspondence", "label");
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
