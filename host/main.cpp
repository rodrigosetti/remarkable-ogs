#include <QJSValue>
#include <QDir>
#include <QFile>
#include <QGuiApplication>
#include <QScreen>
#include <QQuickView>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickItem>
#include "Endpoint.h"
#include "Acceptance.h"
#include <QProcess>
#include <QTemporaryDir>
#include <QResource>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTest>
#include <QTimer>
#ifdef Q_OS_MACOS
#include <libproc.h>
#include <unistd.h>
#include <mach/mach_time.h>
#include <IOKit/pwr_mgt/IOPMLib.h>
#endif

static void require(bool ok, const char *label) {
    if (!ok)
        qFatal("Goban: %s", label);
}

static void settle(int ms) {
    QEventLoop loop;
    QTimer::singleShot(ms, &loop, &QEventLoop::quit);
    loop.exec();
}

#ifdef Q_OS_MACOS
class LiveAssertion {
    IOPMAssertionID id = kIOPMNullAssertionID;

  public:
    void set(bool active) {
        if (active && !id) {
            if (IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleSystemSleep,
                                            kIOPMAssertionLevelOn, CFSTR("Live OGS game"),
                                            &id) != kIOReturnSuccess)
                qWarning("Unable to prevent idle sleep during play");
        } else if (!active && id) {
            IOPMAssertionRelease(id);
            id = kIOPMNullAssertionID;
        }
    }
    ~LiveAssertion() { set(false); }
};

static rusage_info_v2 usage(pid_t pid) {
    rusage_info_v2 u{};
    require(proc_pid_rusage(pid, RUSAGE_INFO_V2, reinterpret_cast<rusage_info_t *>(&u)) == 0,
            "proc_pid_rusage");
    return u;
}
static void report(const char *name, rusage_info_v2 before, rusage_info_v2 after, quint64 ticks) {
    // Darwin reports CPU in mach_absolute_time ticks, not nanoseconds on arm64.
    const double cpu =
        100.0 *
        (after.ri_user_time + after.ri_system_time - before.ri_user_time - before.ri_system_time) /
        ticks;
    qInfo("%s: %.3f%% CPU, %llu interrupt wakeups, %llu package idle wakeups", name, cpu,
          after.ri_interrupt_wkups - before.ri_interrupt_wkups,
          after.ri_pkg_idle_wkups - before.ri_pkg_idle_wkups);
}
#endif

static void exercise(QQuickView &view, QProcess &child, const QString &mode) {
    auto *root = view.rootObject();
    auto read = [root](const char *key) { return root->property(key).toInt(); };
    auto screen = [root] { return root->property("screen").toString(); };
    auto send = [root](QVariantMap data) {
        require(QMetaObject::invokeMethod(root, "send", Q_ARG(QVariant, QVariant(data))),
                "intent delivery");
        settle(60);
    };
    auto photo = [&](QString name) {
        const auto image = view.grabWindow();
        require(image.size() == QSize(1404, 1872), "screenshot dimensions");
        QDir().mkpath("dist/screenshots");
        require(image.save("dist/screenshots/" + name + ".png"), "save screenshot");
    };
    auto click = [&](int x, int y) {
        QTest::mouseClick(&view, Qt::LeftButton, Qt::NoModifier, QPoint(x, y));
    };
    require(QTest::qWaitFor(
                [&] {
                    if (mode != "signin")
                        return screen() == "play";
                    const auto session = root->property("session").value<QJSValue>();
                    return screen() == "signin" && !session.property("busy").toBool();
                },
                5000),
            "waiting for backend initialization");
    settle(120);
    if (mode == "signin") {
        const auto session = root->property("session").value<QJSValue>();
        require(screen() == "signin" && !session.property("busy").toBool() &&
                    !session.property("online").toBool() && !session.property("saved").toBool() &&
                    session.property("user").toString().isEmpty(),
                "idle sign-in without an account");
        auto press = [&](const char *name) {
            auto *button = root->findChild<QQuickItem *>(name);
            require(button && button->isVisible() && button->isEnabled(), name);
            const auto top = button->mapToScene(QPointF(0, 0));
            const auto bottom = button->mapToScene(QPointF(button->width(), button->height()));
            require(QRectF(0, 0, view.width(), view.height()).contains(QRectF(top, bottom)),
                    "Settings navigation fits portrait viewport");
            const auto center = (top + bottom) / 2;
            click(qRound(center.x()), qRound(center.y()));
        };
        press("openSettings");
        require(QTest::qWaitFor([&] { return screen() == "settings"; }, 2000), "open Settings");
        require(!root->findChild<QQuickItem *>("signIn")->isVisible(), "Settings hides the lobby");
        photo("settings");
        press("settingsBack");
        require(QTest::qWaitFor([&] { return screen() == "signin"; }, 2000), "back to main lobby");
        const auto returned = root->property("session").value<QJSValue>();
        require(!returned.property("online").toBool() && !returned.property("busy").toBool() &&
                    !returned.property("saved").toBool() &&
                    returned.property("user").toString().isEmpty() && !root->property("inGame").toBool(),
                "Settings navigation preserves the signed-out lobby");
        photo("signin");
        qInfo("UI passed: Settings and Back at 1404×1872 without an account or game");
        return;
    }
    const int paints = read("paints"), changes = read("clockChanges"), stones = read("stoneChanges");
    require(paints > 0 && stones > 0, "initial board render");
    if (mode == "profile") {
#ifdef Q_OS_MACOS
        auto host = usage(getpid()), backend = usage(child.processId());
        const auto start = mach_absolute_time();
        settle(5000);
        const auto ticks = mach_absolute_time() - start;
        report("Qt host", host, usage(getpid()), ticks);
        report("Rust backend", backend, usage(child.processId()), ticks);
        qInfo("5s real time: %d clock changes, %d paints", read("clockChanges") - changes,
              read("paints") - paints);
        require(read("paints") == paints && read("clockChanges") > changes, "idle rendering");
        return;
#else
        Q_UNUSED(child);
        qFatal("Goban: profiling requires macOS");
#endif
    }
    photo("midgame");
    send({{"action", "advance"}, {"ms", 120000}});
    require(QTest::qWaitFor([&] { return read("simulated") == 120000; }, 3000), "fake time delivery");
    settle(100);
    qInfo("120s simulated: %d timer wakes, %d clock text changes, %d additional grid paints, %d stone "
          "changes",
          read("wakeups"), read("clockChanges") - changes, read("paints") - paints,
          read("stoneChanges") - stones);
    require(read("clockChanges") - changes >= 119 && read("paints") == paints &&
                read("stoneChanges") == stones,
            "static board budget");
    require(root->property("black").value<QJSValue>().property("overtime").toBool(),
            "overtime transition");
    photo("byoyomi");
    send({{"action", "connection"}, {"online", false}});
    photo("reconnect");
    click(54, 288);
    require(read("preview") == -1, "offline move lock");
    send({{"action", "connection"}, {"online", true}});
    click(510, 1800);
    photo("confirm-pass");
    click(54, 288);
    require(read("preview") == -1, "board locked during pass confirmation");
    click(360, 1800); // Keep playing
    for (int divisor : {1, 2}) {
        view.resize(1404 / divisor, 1872 / divisor);
        settle(80);
        for (int p : {0, 18, 342, 360}) {
            click((54 + 72 * (p % 19)) / divisor, (288 + 72 * (p / 19)) / divisor);
            require(read("preview") == p, "corner hit test");
        }
    }
    QTest::mousePress(&view, Qt::LeftButton, Qt::NoModifier, QPoint(27, 144));
    QTest::mouseMove(&view, QPoint(135, 288));
    require(read("preview") == 79, "drag adjustment");
    QTest::mouseRelease(&view, Qt::LeftButton, Qt::NoModifier, QPoint(135, 80));
    require(read("preview") == -1, "drag off board");
    auto *board = root->findChild<QQuickItem *>("board");
    auto stone = [board](int index) {
        QVariant color;
        require(board && QMetaObject::invokeMethod(board, "at", Q_RETURN_ARG(QVariant, color),
                                                   Q_ARG(QVariant, QVariant(index))),
                "inspect intersection");
        return color.toInt();
    };
    require(stone(60) == 2, "capture target");
    const auto session = [&] { return root->property("session").value<QJSValue>(); };
    const int moveNo = session().property("moveNo").toInt(), turn = session().property("turn").toInt();
    click(135, 288);
    require(read("preview") == 79, "capture preview");
    click(141, 288); // Same intersection, different pixel.
    require(read("preview") == -1, "repeat tap clears candidate");
    click(590, 902); // Play must now be disabled.
    settle(60);
    require(stone(60) == 2 && stone(79) == 0 && session().property("moveNo").toInt() == moveNo &&
                session().property("turn").toInt() == turn,
            "repeat tap leaves the position and turn unchanged");
    click(255, 900);
    require(root->property("confirming").value<QJSValue>().isObject(), "repeat tap restores Pass");
    click(180, 900); // Keep playing
    click(135, 288);
    require(read("preview") == 79, "third tap previews again");
    settle(60); // Let the row replace Undo with Cancel.
    click(412, 900);
    require(read("preview") == -1, "Cancel still clears candidate");
    click(135, 288);
    click(590, 902);
    require(QTest::qWaitFor([&] { return stone(60) == 0 && stone(79) == 1; }, 2000), "capture");
    view.resize(1404, 1872);
    settle(100);
    click(825, 1800);
    require(QTest::qWaitFor([&] { return stone(60) == 2 && stone(79) == 0; }, 2000),
            "practice undo restores capture");
    click(510, 1800);
    click(1040, 1800); // Confirm pass
    require(QTest::qWaitFor([&] { return screen() == "scoring"; }, 2000), "two passes");
    click(54 + 14 * 72, 288 + 15 * 72);
    settle(120);
    photo("scoring");
    click(940, 1800);
    settle(60);
    require(screen() == "result", "local agreement");
    click(1150, 1800);
    settle(60);
    require(screen() == "lobby", "return to lobby");

    auto *header = root->findChild<QQuickItem *>("gameHeader");
    require(header, "game header");
    auto notice = [&] {
        require(header->isVisible() && !header->property("truncated").toBool() &&
                    header->property("text").toString().contains("YOUR TURN   /   OPPONENT PASSED"),
                "unclipped opponent pass notice");
    };
    auto receive = [root](const QVariantMap &msg) {
        require(QMetaObject::invokeMethod(root, "receive", Q_ARG(QVariant, QVariant(msg))),
                "deliver local status or clock fixture");
    };
    for (const auto *connection : {"Offline", "Remote engine", "Connected"}) {
        const QVariantMap status{{"kind", "status"}, {"screen", "play"}, {"connection", connection},
                                 {"mine", 1}, {"turn", 1}, {"moveNo", 218}, {"opponentPassed", true},
                                 {"canPlay", true}, {"canAct", true}, {"online", true},
                                 {"black", "You"}, {"white", "Opponent"}, {"terms", ""},
                                 {"local", false}, {"result", ""}};
        receive(status);
        settle(60);
        notice();
    }
    photo("opponent-passed");
    click(54, 288);
    settle(60); // Let the row replace Request undo with Cancel before clicking it.
    require(read("preview") == 0, "preview after opponent pass");
    notice();
    click(825, 1800);
    require(read("preview") == -1, "cancel after opponent pass");
    notice();
    QVariantMap status{{"kind", "status"}, {"screen", "play"}, {"connection", "Connected"},
                       {"result", ""}, {"correspondence", false}, {"canBackToGames", false},
                       {"mine", 2}, {"turn", 2}, {"moveNo", 40}, {"local", false}, {"online", true},
                       {"canPlay", true}, {"canAct", true}, {"clockSystem", "fischer"},
                       {"white", "An exceptionally long player name"}, {"black", "Opponent"},
                       {"terms", "Rated  /  Japanese  /  Fischer 10m + 10s (max 1h)  /  H0  /  Komi 6.5"}};
    auto clocks = [&](QString name, QString text, QString detail) {
        const bool canadian = status["clockSystem"] == "canadian";
        const QVariantMap face{{"text", text}, {"overtime", canadian}, {"moves_left", 12}};
        for (int color : {1, 2})
            receive({{"kind", "clock"}, {"color", color}, {"value", face}});
        receive(status);
        settle(60);
        require(!header->property("truncated").toBool() &&
                    header->property("text").toString().contains(status.value("pause").toString()),
                "visible pause reason");
        auto check = [root](QString object, QString expected) {
            const auto labels = root->findChildren<QQuickItem *>(object);
            require(labels.size() == 2, "both player panels");
            for (auto *label : labels)
                require(label->isVisible() && label->property("text").toString() == expected &&
                            label->property("paintedWidth").toReal() <= label->width() &&
                            label->property("paintedHeight").toReal() <= label->height(),
                        "unclipped clock label");
        };
        check("clockDetail", detail);
        check("clockDigits", (status.value("clockUncertain").toBool() ? "? " : "") + text);
        photo(name);
    };
    clocks("fischer", "09:58", "");
    status["correspondence"] = status["canBackToGames"] = true;
    status["terms"] = "Rated  /  AGA  /  Fischer 3d + 1d (max 7d)  /  H0  /  Komi 7.5";
    clocks("daily", "2d 14h", "");
    status["pause"] = "Vacation";
    clocks("paused", "2d 14h", "");
    status.remove("pause");
    status["clockSystem"] = "canadian";
    status["terms"] = "Unrated  /  Chinese  /  Canadian 3d + 12 stones / 180d  /  H0  /  Komi 7.5";
    status["online"] = status["canPlay"] = status["canAct"] = false;
    status["connection"] = "Reconnecting";
    status["clockUncertain"] = true;
    status["note"] = "Connection lost. The server clock may still be running.";
    clocks("daily-reconnect", "123d 14h", "CANADIAN\n12 stones");
    status["clockSystem"] = "none";
    status["untimed"] = true;
    status["terms"] = "Unrated  /  Japanese  /  Untimed  /  H0  /  Komi 6.5";
    status["online"] = status["canPlay"] = status["canAct"] = true;
    status["connection"] = "Connected";
    status["clockUncertain"] = false;
    status.remove("note");
    clocks("untimed", "Untimed", "");
    qInfo("UI passed: corners at 1:1 and 1:2, drag, capture, undo, overtime, reconnect, scoring, result, "
          "lobby, unclipped opponent pass notice through preview and cancellation");
}

int main(int argc, char **argv) {
    if (argc != 3)
        return 2;
    const QString mode = argv[1], appDir = argv[2];
    const bool verify = mode == "verify";
    if (verify)
        qputenv("QT_QPA_PLATFORM", "offscreen");
    QGuiApplication app(argc, argv);
    if (mode == "board-acceptance") {
        QQuickView view;
        view.setInitialProperties({{"size", qEnvironmentVariableIntValue("GOBAN_TEST_SIZE")}});
        view.setSource(QUrl::fromLocalFile(appDir));
        require(view.rootObject(), "board acceptance fixture");
        view.show();
        return Acceptance(view).run(false);
    }
    QFile manifest(appDir + "/manifest.json");
    require(manifest.open(QFile::ReadOnly), "manifest");
    auto config = QJsonDocument::fromJson(manifest.readAll()).object();
    auto path = "/package" + config["entry"].toString();
    require(QResource::registerResource(appDir + "/resources.rcc", "/package") &&
                QFile::exists(":" + path),
            "RCC entry");
    qmlRegisterType<Endpoint>("net.asivery.AppLoad", 1, 0, "AppLoad");
    QQuickView view;
    view.setResizeMode(QQuickView::SizeRootObjectToView);
    // The list uses Date.now(); the board gets the same epoch via net/pong.
    if (mode == "acceptance" && !qEnvironmentVariableIsEmpty("GOBAN_TEST_NOW")) {
        const auto now = qEnvironmentVariable("GOBAN_TEST_NOW").toLongLong();
        const auto date = view.engine()->evaluate(QString("({now: () => %1})").arg(now));
        view.rootContext()->setContextProperty("Date", QVariant::fromValue(date));
    }
    view.setSource(QUrl("qrc:" + path));
    if (!view.rootObject())
        return 1;
    auto endpoint = view.rootObject()->findChild<Endpoint *>();
    require(endpoint && endpoint->property("applicationID").toString() == config["id"].toString(),
            "AppLoad ID");
    if (verify) {
        qInfo() << "Verified" << path;
        return 0;
    }
#ifdef Q_OS_MACOS
    LiveAssertion assertion;
    if (mode == "live") {
        QObject::connect(endpoint, &Endpoint::messageReceived, &view, [&view, &assertion] {
            const auto session = view.rootObject()->property("session").value<QJSValue>();
            const auto screen = session.property("screen").toString();
            assertion.set(!session.property("local").toBool() &&
                      !session.property("correspondence").toBool() &&
                      (screen == "play" || screen == "scoring"));
        });
    }
#endif
    QTemporaryDir tmp("/tmp/goban-XXXXXX");
    require(tmp.isValid() && endpoint->server.listen(tmp.filePath("app.sock")), "private socket");
    QProcess child;
    auto env = QProcessEnvironment::systemEnvironment();
    env.insert("GOBAN_HOST", "1");
    const bool localGame = mode == "offline-acceptance" || mode == "remote-acceptance";
    const bool acceptance = mode == "acceptance" || localGame;
    const bool test = mode == "probe" || mode == "profile" || mode == "signin" || acceptance;
    if (test) {
        const auto home = tmp.filePath("home");
        require(QDir().mkpath(home), "private test home");
        env.insert("HOME", home);
        env.remove("OGS_CLIENT_ID");
        // Acceptance drivers supply their own directories to test saved settings across launches.
        if (!acceptance)
            env.remove("GOBAN_OFFLINE_DIR");
    }
    env.insert("GOBAN_MODE", mode == "signin" || localGame ? "live" : mode == "profile" ? "dev" : mode);
    child.setProcessEnvironment(env);
    child.setProcessChannelMode(QProcess::ForwardedChannels);
    child.start(appDir + "/backend/entry", {endpoint->server.fullServerName()});
    require(child.waitForStarted(), "launch backend");
    QObject::connect(&child, &QProcess::finished, &app, [] { QCoreApplication::exit(1); });
    QObject::connect(view.rootObject(), SIGNAL(close()), &view, SLOT(close()));
    view.setTitle("Goban");
    const int h = test ? 1872 : qMin(1000, app.primaryScreen()->availableGeometry().height() - 80);
    view.resize(h * 3 / 4, h);
    view.show();
    int result = 0;
    if (acceptance)
        result = Acceptance(view).run(mode == "offline-acceptance");
    else if (test)
        exercise(view, child, mode);
    else
        result = app.exec();
    QMetaObject::invokeMethod(view.rootObject(), "unloading");
    if (child.state() != QProcess::NotRunning && !child.waitForFinished(3000)) {
        child.kill();
        child.waitForFinished();
        return 1;
    }
    require(child.exitStatus() == QProcess::NormalExit && child.exitCode() == 0, "backend exit status");
    qInfo("Backend exited normally");
    return result;
}
