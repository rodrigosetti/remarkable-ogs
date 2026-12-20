#pragma once
#include <QElapsedTimer>
#include <QFile>
#include <QJSValue>
#include <QJsonDocument>
#include <QJsonObject>
#include <QQuickItem>
#include <QQuickView>
#include <QTest>
#include <stdexcept>

// The controller supplies independent GTP observations, never UI state to install.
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
    void button(const QString &label) {
        QQuickItem *item = nullptr;
        until([&] { return (item = find(root, "label", label)) != nullptr; },
              qPrintable("missing or disabled: " + label));
        tap(item->mapToScene(item->boundingRect().center()).toPoint());
    }
    static QPoint point(int i) { return {54 + 72 * (i % 19), 288 + 72 * (i / 19)}; }
    void save(const QImage &image, const QString &name) {
        if (!image.save(directory + "/" + side + "-" + name + ".png"))
            throw std::runtime_error("cannot save screenshot");
    }
    void board(const QJsonObject &cmd) {
        ply = cmd["ply"].toInt();
        const bool mine = cmd["mine"].toBool();
        until([&] {
            return field("screen").toString() == "play" && field("moveNo").toInt() == ply &&
                   field("canAct").toBool() && !field("undo").isObject() &&
                   field("canPlay").toBool() == mine;
        }, "move count, pending state or playable side");
        const auto expected = cmd["stones"].toString();
        const auto image = view.grabWindow();
        if (expected.size() != 361 || image.size() != QSize(1404, 1872))
            throw std::runtime_error("board or screenshot dimensions");
        auto dark = [&](QPoint p) { return qGray(image.pixel(p)) < 128; };
        for (int i = 0; i < 361; ++i) {
            const auto p = point(i);
            // Radius 23 is solid; radius 32 crosses the white stone's black rim.
            // Both samples miss grid lines, star points and last-move markers.
            const int color = dark(p + QPoint(20, 12)) ? 1 : dark(p + QPoint(24, 21)) ? 2 : 0;
            if (expected[i].digitValue() != color ||
                (color && dark(p) != ((color == 1) != (i == cmd["last"].toInt())))) {
                qWarning("intersection (%d,%d): expected %d, rendered %d, last=%d", i % 19, i / 19,
                         expected[i].digitValue(), color, cmd["last"].toInt());
                throw std::runtime_error("board pixels or last-move marker disagree with GNU Go");
            }
        }
        if (!ply) {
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
    void dispatch(const QJsonObject &cmd) {
        const auto action = cmd["action"].toString();
        if (action == "join") {
            screen("signin");
            button("Sign in with OGS");
            screen("lobby");
            button("Resume #42");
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
            const auto marks = cmd["stones"].toString();
            const auto cells = cmd["board"].toString();
            for (int i = 0; i < marks.size(); i += 2) {
                const int p = marks[i].unicode() - 'a' + 19 * (marks[i + 1].unicode() - 'a');
                // Both diagonals must cross the stone, including at marked empty points.
                for (int dx : {-13, 13}) {
                    const bool dark = qGray(image.pixel(point(p) + QPoint(dx, 13))) < 128;
                    if (dark == (cells[p] == '1'))
                        throw std::runtime_error("missing scoring cross");
                }
            }
            save(image, "scoring");
            button("Accept score");
        } else if (action == "finish") {
            screen("result");
            if (!find(root, "text", cmd["result"].toString()))
                throw std::runtime_error("wrong visible winner or result");
            save(view.grabWindow(), "result");
            button("Lobby");
            screen("lobby");
            if (!find(root, "label", "Select rated play"))
                throw std::runtime_error("lobby did not restore controls");
            save(view.grabWindow(), "lobby");
        } else {
            throw std::runtime_error("unknown acceptance command");
        }
    }

  public:
    explicit Acceptance(QQuickView &window)
        : view(window), root(view.rootObject()), side(qEnvironmentVariable("GOBAN_TEST_PLAYER")),
          directory(qEnvironmentVariable("GOBAN_TEST_DIR")) {}
    int run() {
        QFile input;
        input.open(stdin, QIODevice::ReadOnly | QIODevice::Unbuffered);
        try {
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
