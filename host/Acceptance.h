#pragma once
#include "QtDriver.h"
#include <QFile>
#include <QInputMethodEvent>
#include <QJSValue>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSet>
#include <QSignalSpy>
#include <cmath>

// Read QML labels for synchronization; inspect rendered pixels for the board.
class Acceptance : private QtDriver {
    QString side, directory;
    int ply = 0;
    QJSValue reviewAtPress;

    QJSValue field(const char *key) const {
        return root->property("session").value<QJSValue>().property(key);
    }
    void screen(const QString &expected) {
        until([&] { return field("screen").toString() == expected; }, "expected screen '" + expected + "'");
    }
    void controls(const QJsonObject &cmd) {
        const auto states = cmd["controls"].toObject();
        for (auto it = states.begin(); it != states.end(); ++it) {
            auto *item = find(root, "label", it.key(), true);
            if (!item || item->isEnabled() != it.value().toBool())
                throw std::runtime_error(("missing or wrong eligibility: " + it.key()).toStdString());
        }
        for (auto text : cmd["absent"].toArray())
            if (find(root, "text", text.toString(), true))
                throw std::runtime_error(("unexpected visible text: " + text.toString()).toStdString());
        for (auto label : cmd["absentLabels"].toArray())
            if (find(root, "label", label.toString(), true))
                throw std::runtime_error(("unexpected visible control: " + label.toString()).toStdString());
        for (auto name : cmd["absentObjects"].toArray())
            if (find(root, "objectName", name.toString(), true))
                throw std::runtime_error(("unexpected visible item: " + name.toString()).toStdString());
    }
    void row(const QJsonObject &cmd) {
        const auto name = "gameRow" + QString::number(cmd["index"].toInt());
        const auto texts = cmd["texts"].toArray();
        until([&] {
            auto *item = find(root, "objectName", name, true);
            if (!item || item->isEnabled() != cmd["enabled"].toBool(true))
                return false;
            for (auto text : texts)
                if (!find(item, "text", text.toString(), true))
                    return false;
            return true;
        }, "wrong row: " + name + " " + texts.first().toString());
    }
    void clocks(const QJsonObject &cmd) {
        // Match each name, bank and clock family in its own visible panel.
        const auto faces = cmd["clocks"].toArray();
        until([&] {
            int seen = 0;
            for (auto *digits : root->findChildren<QQuickItem *>("clockDigits")) {
                if (!digits->isVisible())
                    continue;
                const int side = digits->mapToScene(QPointF()).y() < 234 ? 0 : 1;
                const auto face = faces.at(side).toArray();
                auto *panel = digits->parentItem();
                auto *detail = find(panel, "objectName", "clockDetail");
                if (!find(panel, "text", face.at(0).toString()) ||
                    digits->property("text").toString() != face.at(1).toString() ||
                    !detail || detail->property("text").toString() != face.at(2).toString())
                    return false;
                seen |= 1 << side;
            }
            return seen == 3;
        }, "wrong visible players, clock digits or clock details");
    }
    static bool dark(const QImage &image, QPoint p) { return qGray(image.pixel(p)) < 128; }
    QString checkThumbnails(const QImage &image, const QJsonObject &rows) {
        constexpr int side = 144;
        if (image.size() != QSize(1404, 1872))
            return "thumbnail screenshot dimensions";
        for (auto it = rows.begin(); it != rows.end(); ++it) {
            const int slot = it.key().toInt();
            const int left = image.width() - 60 - side, top = 509 + 173 * slot;
            const auto cells = it.value().toString();
            const auto fail = [&](const QString &message) {
                return QString("thumbnail row %1: %2").arg(slot).arg(message);
            };
            if (slot < 0 || slot >= 7)
                return fail("outside page");
            if (it.value().isNull()) {
                // Without a board, a Use OGS reason may occupy its lower half.
                for (int y = top; y < top + side / 2; ++y)
                    for (int x = left; x < left + side; ++x)
                        if (dark(image, {x, y}))
                            return fail("expected no board");
                continue;
            }

            const int size = std::lround(std::sqrt(cells.size()));
            if ((size != 9 && size != 13 && size != 19) || cells.size() != size * size)
                return fail("invalid board expectation");
            // Work from the viewport, not QML item properties or its preview binding.
            const qreal pitch = side / (size + 0.5);
            const auto mid = [pitch](int i) { return pitch * (i + 0.75); };
            const int lineCrossing = std::floor(mid(0) + pitch / 2);
            for (int i = 0; i < size; ++i) {
                const int line = std::floor(mid(i));
                bool horizontal = false, vertical = false;
                for (int offset : {-1, 0, 1}) {
                    horizontal |= qGray(image.pixel(left + lineCrossing, top + line + offset)) < 220;
                    vertical |= qGray(image.pixel(left + line + offset, top + lineCrossing)) < 220;
                }
                if (!horizontal || !vertical)
                    return fail(QString("missing %1×%1 grid line %2").arg(size).arg(i));
            }
            // Sample the center for marker polarity and an off-axis annulus for
            // the stone rim. The annulus misses grid lines and the marker, even on 19×19.
            for (int i = 0; i < cells.size(); ++i) {
                const int cell = cells.at(i).digitValue();
                const qreal cx = left + mid(i % size), cy = top + mid(i / size);
                const int x = std::floor(cx), y = std::floor(cy), reach = std::ceil(pitch / 2);
                bool rim = false;
                for (int dy = -reach; dy <= reach && !rim; ++dy) {
                    for (int dx = -reach; dx <= reach && !rim; ++dx) {
                        const qreal sx = x + dx + 0.5 - cx, sy = y + dy + 0.5 - cy;
                        const qreal r2 = sx * sx + sy * sy;
                        if (std::abs(sx) < 1.2 || std::abs(sy) < 1.2 ||
                            r2 < 0.28 * 0.28 * pitch * pitch || r2 > 0.50 * 0.50 * pitch * pitch)
                            continue;
                        rim = qGray(image.pixel(x + dx, y + dy)) < 155;
                    }
                }
                if (cell < 0 || cell > 4 || rim != (cell != 0) ||
                    (cell && dark(image, {x, y}) != (cell == 1 || cell == 4)))
                    return fail(QString("wrong stone or marker at (%1,%2), expected %3")
                                    .arg(i % size).arg(i / size).arg(cell));
            }
        }
        return {};
    }
    void thumbnails(const QJsonObject &cmd) {
        screen("lobby");
        const auto rows = cmd["rows"].toObject();
        QImage image;
        QString failure;
        try {
            until([&] {
                image = view.grabWindow();
                failure = checkThumbnails(image, rows);
                return failure.isEmpty();
            }, "wrong thumbnail pixels");
        } catch (const std::runtime_error &) {
            throw std::runtime_error(failure.toStdString());
        }
        if (cmd.contains("photo"))
            save(image, cmd["photo"].toString());
    }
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
        const auto expected = field("screen").toString() == "review" ? QRectF(62, 234, 1280, 1280)
                                                                     : QRectF(0, 234, 1404, 1404);
        if (bounds != expected || bounds.bottom() > view.height())
            throw std::runtime_error("board is not in its expected tablet viewport");
        // Derive the expected grid from the viewport and settings, not from QML's hit mapping.
        const int margin = field("showCoordinates").toBool() ? 24 : 0;
        const auto pitch = (bounds.width() - margin) / (size + 0.5);
        return {item, size, margin + 0.75 * pitch, pitch};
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
        const bool submitted = cmd["submitted"].toBool();
        const bool uncertain = cmd["uncertain"].toBool();
        until([&] {
            return field("screen").toString() == "play" && field("moveNo").toInt() == ply &&
                   field("canAct").toBool() == !(pending || disconnected || submitted) && !field("undo").isObject() &&
                   field("disconnected").toBool() == disconnected && field("busy").toBool() == (pending || uncertain) &&
                   field("pending").toBool() == submitted && field("uncertain").toBool() == uncertain &&
                   field("canPlay").toBool() == mine;
        }, "move count, pending state or playable side");
        if (cmd.contains("clocks")) {
            clocks(cmd);
            auto *header = control(cmd["header"].toString(), "text");
            if (cmd.contains("lock")) {
                auto *lock = control(cmd["lock"].toString(), "text");
                if (header->property("truncated").toBool() ||
                    header->y() + header->property("contentHeight").toReal() > lock->y() ||
                    lock->x() + lock->width() > header->x() + header->width())
                    throw std::runtime_error("turn or pause reason does not fit in the header");
            }
            control(cmd["message"].toString(), "text");
            controls(cmd);
        }
        position(cmd);
    }
    void review(const QJsonObject &cmd) {
        screen("review");
        QSignalSpy changes(root, SIGNAL(sessionChanged()));
        if (cmd.contains("step"))
            button(cmd["step"].toString());
        ply = cmd["ply"].toInt();
        until([&] { return field("moveNo").toInt() == ply; }, "review move number");
        control(cmd["message"].toString(), "text");
        controls(cmd);
        position(cmd);
        if (cmd.contains("step") && changes.count() != 1)
            throw std::runtime_error("review step did not publish exactly one destination");
    }
    void fittingActions(const QJsonArray &labels, const QRectF &area) {
        for (const auto &label : labels) {
            auto *action = control(label.toString());
            polish(*action);
            auto *text = find(action, "text", label.toString());
            const auto rect = action->mapRectToScene(action->boundingRect());
            if (!area.contains(rect) || !text || text->property("truncated").toBool()) {
                qWarning() << label.toString() << rect << (text && text->property("truncated").toBool());
                throw std::runtime_error("action label clipped or outside its portrait area");
            }
        }
    }
    void comment(const QJsonObject &cmd) {
        auto *edit = control("reviewComment", "objectName");
        if (cmd.contains("insert")) {
            until([&] { return edit->hasActiveFocus(); }, "comment editor did not take keyboard focus");
            QInputMethodEvent input;
            input.setCommitString(cmd["insert"].toString());
            QCoreApplication::sendEvent(edit, &input);
        }
        if (edit->property("text").toString() != cmd["text"].toString())
            throw std::runtime_error("wrong text in the comment editor");
        controls(cmd);
        fittingActions(cmd["topActions"].toArray(), QRectF(0, 0, 1404, 266));
        if (cmd.contains("photo"))
            save(view.grabWindow(), cmd["photo"].toString());
    }
    static bool annotationInk(const Geometry &grid, const QImage &image, int i, int color,
                              const QString &mark) {
        const auto ink = [&](qreal x, qreal y) { return dark(image, grid.point(i, x, y)) == (color != 1); };
        if (mark == "triangle") return ink(0, -16) && ink(6, 10) && !ink(10, -10);
        if (mark == "circle") return ink(10, 10) && ink(14, 0) && !ink(13, 13);
        if (mark == "square") return ink(14, 10) && ink(6, -14) && !ink(8, 8);
        if (mark == "cross") return ink(10, 10) && ink(-10, 10) && !ink(12, 6);
        if (mark == "selected") return ink(7, 7) && ink(7, -7) && !ink(12, 12);
        return false;
    }
    void position(const QJsonObject &cmd) {
        const auto grid = geometry(expectedSize(cmd));
        const auto expected = cmd["stones"].toString();
        until([&] { return grid.item->property("paints").toInt() > 0; }, "board never painted");
        const auto annotations = cmd["annotations"].toObject();
        if (field("screen").toString() == "review")
            until([&] {
                return QJsonObject::fromVariantMap(field("review").property("marks").toVariant().toMap()) == annotations;
            }, "wrong current-node board annotations");
        QImage image = view.grabWindow();
        grid.checkDimensions(image, expected);
        if (!annotations.isEmpty())
            until([&] {
                image = view.grabWindow();
                for (auto it = annotations.begin(); it != annotations.end(); ++it) {
                    const auto i = it.key().toInt();
                    if (!annotationInk(grid, image, i, expected[i].digitValue(), it.value().toString()))
                        return false;
                }
                return true;
            }, "missing or low-contrast annotation glyph");
        if (!dark(image, grid.point(0, 36, 0)) ||
            !dark(image, grid.point(grid.count() - 1, 0, -36)))
            throw std::runtime_error("missing board grid at viewport corners");
        const int last = cmd["last"].toInt(-1);
        if (last < -1 || last >= grid.count() || (last >= 0 && expected[last] == '0'))
            throw std::runtime_error("last move is not on a stone");
        if (root->property("preview").toInt() != -1 || grid.item->property("last").toInt() != last)
            throw std::runtime_error("stale preview or last move");
        const auto markers = cmd["markers"].toObject();
        for (int i = 0; i < grid.count(); ++i) {
            const auto key = QString::number(i);
            const bool annotated = annotations.contains(key);
            if (markers.contains(key)) {
                const auto *marker = control("reviewMarker" + key, "objectName");
                const auto badge = marker->mapRectToScene(marker->boundingRect());
                const auto point = grid.point(i);
                const auto hitCell = QRectF(grid.point(i, -36, -36), grid.point(i, 36, 36));
                if (expected[i] != '0' || marker->property("text").toString() != markers[key].toString() ||
                    (annotated ? !hitCell.contains(badge) || badge.center().x() <= point.x() ||
                                     badge.center().y() >= point.y()
                               : badge.center().toPoint() != point ||
                                     !dark(image, grid.point(i, -25, -12)) || dark(image, grid.point(i, -20, -18))))
                    throw std::runtime_error("missing or misplaced review continuation");
                continue;
            }
            const int color = grid.stone(image, i);
            if (expected[i].digitValue() != color ||
                (!annotated && color && dark(image, grid.point(i)) != ((color == 1) != (i == last)))) {
                qWarning("intersection (%d,%d): expected %d, rendered %d, last=%d", i % grid.size, i / grid.size,
                         expected[i].digitValue(), color, last);
                throw std::runtime_error("board pixels or last-move marker disagree with GNU Go");
            }
            if (!annotated) {
                if (!color && grid.territory(image, i))
                    throw std::runtime_error("territory shown during play");
                grid.checkCross(image, i, color, false);
            }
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
            control("Correspondence", "text");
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
            button("Resume live game");
            screen("live");
            control("Resume", "text");
            if (find(root, "label", "Find rated game"))
                throw std::runtime_error("search offered alongside live game");
            save(view.grabWindow(), "resume");
            button(cmd["opponent"].toString(), "text");
            until([&] { return field("busy").toBool(); }, "resume was not submitted");
        } else if (action == "row") {
            row(cmd);
        } else if (action == "thumbnails") {
            thumbnails(cmd);
        } else if (action == "setting") {
            screen("settings");
            const auto label = cmd["label"].toString();
            if (cmd["toggle"].toBool())
                button(label);
            auto *item = control(label, "label");
            const auto state = cmd["checked"].toBool() ? "On" : "Off";
            until([&] { return find(item, "text", state) != nullptr; }, "wrong setting state");
            if (cmd.contains("photo"))
                save(view.grabWindow(), cmd["photo"].toString());
        } else if (action == "inspect") {
            if (cmd.contains("screen"))
                screen(cmd["screen"].toString());
            if (cmd.contains("text"))
                control(cmd["text"].toString(), "text");
            if (cmd.contains("label"))
                control(cmd["label"].toString(), "label");
            fittingActions(cmd["headerActions"].toArray(), QRectF(0, 0, 1404, 112));
            controls(cmd);
            if (cmd.contains("photo"))
                save(view.grabWindow(), cmd["photo"].toString());
        } else if (action == "open") {
            screen("lobby");
            if (cmd.contains("point")) {
                const auto p = cmd["point"].toArray();
                tap({p.at(0).toInt(), p.at(1).toInt()});
            } else {
                button(cmd["opponent"].toString(), "text");
            }
            until([&] { return field("busy").toBool(); }, "open was not submitted");
        } else if (action == "pending") {
            until([&] { return field("pending").toBool(); }, "submission not pending");
            auto *back = root->findChild<QQuickItem *>("backToGames");
            if (!back || !back->isVisible() || back->isEnabled())
                throw std::runtime_error("Back not locked during submission");
            tap(*back);
            if (field("canAct").toBool() || field("canPlay").toBool())
                throw std::runtime_error("action available before confirmation");
        } else if (action == "back") {
            const auto grid = geometry(expectedSize(cmd));
            const int changes = grid.item->property("changes").toInt();
            const int last = grid.item->property("last").toInt();
            button("Back to games");
            screen("lobby");
            if (grid.item->property("changes").toInt() != changes || grid.item->property("last").toInt() != last)
                throw std::runtime_error("Back changed stones or last move");
            if (root->property("preview").toInt() != -1 || !root->property("confirming").toString().isEmpty()
                || root->property("undo").value<QJSValue>().isObject() || geometry(expectedSize(cmd)).item->property("counted").toBool())
                throw std::runtime_error("board state survived Back");
            for (const char *key : {"black", "white"})
                if (root->property(key).value<QJSValue>().property("text").toString() != "--:--")
                    throw std::runtime_error("clock survived Back");
        } else if (action == "review") {
            review(cmd);
        } else if (action == "comment") {
            comment(cmd);
        } else if (action == "open-saved") {
            screen("library");
            button("gameRow" + QString::number(cmd["index"].toInt()), "objectName");
        } else if (action == "board") {
            board(cmd);
        } else if (action == "button") {
            tap(*control(cmd["label"].toString(), "label", cmd["includeDisabled"].toBool()));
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
        } else if (action == "gesture") {
            const auto grid = geometry(expectedSize(cmd));
            const auto index = cmd["point"].toInt();
            auto position = index < 0 ? QPoint(1, grid.point(0).y()) : grid.point(index);
            const auto gutter = cmd["gutter"].toString();
            if (!gutter.isEmpty()) {
                const auto nearGrid = grid.inset - grid.pitch / 2 - 10;
                const auto label = grid.item->mapToScene({nearGrid, nearGrid}).toPoint();
                if (gutter == "top")
                    position.setY(label.y());
                else if (gutter == "left")
                    position.setX(label.x());
            }
            const auto phase = cmd["phase"].toString();
            if (phase == "press") {
                reviewAtPress = field("review");
                QTest::mousePress(&view, Qt::LeftButton, Qt::NoModifier, position);
            } else if (phase == "drag") {
                QTest::mouseMove(&view, position);
            } else if (phase == "release") {
                if (cmd["afterReviewStatus"].toBool())
                    until([&] { return !reviewAtPress.strictlyEquals(field("review")); },
                          "review status during gesture");
                QTest::mouseRelease(&view, Qt::LeftButton, Qt::NoModifier, position);
                reviewAtPress = QJSValue();
            } else {
                tap(position);
            }
            if (root->property("preview").toInt() != cmd["preview"].toInt(-1))
                throw std::runtime_error("wrong preview during board gesture");
            controls(cmd);
        } else if (action == "tap-marker-corner") {
            auto *marker = control("reviewMarker" + QString::number(cmd["point"].toInt()), "objectName");
            polish(*marker);
            tap(marker->mapToScene(QPointF(marker->width() - 2, 2)).toPoint());
        } else if (action == "deny-preview") {
            tap(geometry(expectedSize(cmd)).point(cmd["point"].toInt()));
            if (root->property("preview").toInt() != -1)
                throw std::runtime_error("a locked board allowed a preview");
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
            if (action == "preview") {
                controls(cmd);
                const auto grid = geometry(expectedSize(cmd));
                const auto image = view.grabWindow();
                const int side = field("mine").toInt();
                if (grid.stone(image, index) != side || dark(image, grid.point(index, 15, 0)) != (side == 2))
                    throw std::runtime_error("missing rendered preview or square");
                save(image, "preview");
            } else
                button("Play");
        } else if (action == "accept" || action == "score") {
            screen("scoring");
            until([&] { return field("proposal").toString() == cmd["stones"].toString(); },
                  "wrong scoring proposal");
            const auto image = view.grabWindow();
            scoreBoard(image, cmd);
            controls(cmd);
            save(image, cmd["photo"].toString("scoring"));
            if (action == "accept")
                button("Accept score");
        } else if (action == "result") {
            screen("result");
            const auto label = cmd["label"].toString(), exit = cmd["exit"].toString();
            auto *saveAction = control(label, "label");
            auto *exitAction = control(exit, "label");
            auto *text = control(cmd["text"].toString(), "text");
            const auto image = view.grabWindow();
            const auto bounds = [](QQuickItem *item) { return item->mapRectToScene(item->boundingRect()); };
            const auto result = bounds(text), saveBounds = bounds(saveAction), exitBounds = bounds(exitAction);
            const auto *saveLabel = find(saveAction, "text", label);
            const auto *exitLabel = find(exitAction, "text", exit);
            if (image.size() != QSize(1404, 1872) || !image.rect().contains(result.toRect()) ||
                !image.rect().contains(saveBounds.toRect()) || !image.rect().contains(exitBounds.toRect()) ||
                result.intersects(saveBounds) || result.intersects(exitBounds) || saveBounds.intersects(exitBounds) ||
                text->property("truncated").toBool() ||
                text->property("contentWidth").toReal() > text->width() ||
                text->property("contentHeight").toReal() > text->height() ||
                !saveLabel || saveLabel->property("truncated").toBool() ||
                !exitLabel || exitLabel->property("truncated").toBool())
                throw std::runtime_error("result text or actions do not fit the tablet");
            controls(cmd);
            if (cmd.contains("photo"))
                save(image, cmd["photo"].toString());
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
                control("Correspondence", "text");
            }
            save(view.grabWindow(), "lobby");
        } else {
            throw std::runtime_error("unknown acceptance command");
        }
    }

  public:
    explicit Acceptance(QQuickView &window)
        : QtDriver(window), side(qEnvironmentVariable("GOBAN_TEST_PLAYER")),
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
