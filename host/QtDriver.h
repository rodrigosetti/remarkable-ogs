#pragma once
#include <QQuickItem>
#include <QQuickView>
#include <QTest>
#include <stdexcept>

// Native test input and synchronization, independent of the game and fixture.
class QtDriver {
  protected:
    QQuickView &view;
    QQuickItem *root;

  public:
    explicit QtDriver(QQuickView &window) : view(window), root(window.rootObject()) {}

    template <class Predicate>
    static void until(Predicate ready, const QString &expected, int timeoutMs = 4000) {
        if (!QTest::qWaitFor(ready, timeoutMs))
            throw std::runtime_error(QString("timed out after %1 ms: %2").arg(timeoutMs).arg(expected).toStdString());
    }

    static QQuickItem *find(QQuickItem *item, const char *key, const QString &text,
                            bool includeDisabled = false) {
        if (!item->isVisible() || (!includeDisabled && !item->isEnabled()) || item->opacity() == 0)
            return nullptr;
        if (item->width() > 0 && item->height() > 0) {
            const auto rendered = item->property(key).toString();
            if (QStringView(u"text") == QLatin1StringView(key) &&
                item->property("fullText").isValid() && item->property("fullText").toString() == text) {
                const auto suffix = item->property("suffix").toString();
                // Validate the rendered label even when the fixture supplies the full name.
                if (rendered.endsWith(suffix) && !item->property("truncated").toBool() &&
                    item->property("contentWidth").toReal() <= item->width()) {
                    const auto visibleName = rendered.chopped(suffix.size());
                    if (rendered == text || (visibleName.endsWith(QChar(0x2026)) &&
                                             text.startsWith(visibleName.chopped(1))))
                        return item;
                }
            } else if (rendered == text) {
                return item;
            }
        }
        for (auto *child : item->childItems())
            if (auto *match = find(child, key, text, includeDisabled))
                return match;
        return nullptr;
    }

    QQuickItem *control(const QString &value, const char *key = "label", bool includeDisabled = false) {
        QQuickItem *item = nullptr;
        until([&] { return (item = find(root, key, value, includeDisabled)) != nullptr; },
              QString("expected visible %1%2 '%3'").arg(includeDisabled ? "" : "enabled ", key, value));
        return item;
    }

    static void polish(QQuickItem &item) {
        // A just-shown Row or Column can still have its previous geometry.
        if (auto *parent = item.parentItem())
            polish(*parent);
        item.ensurePolished();
    }

    void tap(QPoint point) {
        QTest::mouseClick(&view, Qt::LeftButton, Qt::NoModifier, point);
    }

    void tap(QQuickItem &item) {
        polish(item);
        tap(item.mapToScene(item.boundingRect().center()).toPoint());
    }

    void button(const QString &value, const char *key = "label") { tap(*control(value, key)); }
};
