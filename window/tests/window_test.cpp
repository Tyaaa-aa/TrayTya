#include "bits.h"
#include "dialogs.h"
#include "logpane.h"
#include "mainwindow.h"
#include "panel.h"
#include "servers.h"
#include "table.h"
#include <QtTest>
#include <QtWidgets>

// Runs the real window against tests/fake-engine.sh, so no real server is ever touched.
class WindowTest : public QObject
{
    Q_OBJECT
    QTemporaryDir dir;
    QMenu menu;
    bool enterIsSafe = true;
    QStringList offered;

    void put(const QString &name, const QByteArray &text)
    {
        QFile f(dir.filePath(name));
        QVERIFY(f.open(QIODevice::WriteOnly));
        f.write(text);
    }
    QStringList asked()
    {
        QFile f(dir.filePath("asked"));
        return f.open(QIODevice::ReadOnly) ? QString::fromUtf8(f.readAll()).split('\n', Qt::SkipEmptyParts) : QStringList();
    }
    static QJsonObject server(const char *id, const char *name, const char *state, int port, bool login, const char *note = "", bool adopted = false)
    {
        return {{"id", id}, {"name", name}, {"what", "Dev server"}, {"folder", "/srv"}, {"command", "npm run dev"}, {"port", port},
            {"url", QString("http://localhost:%1").arg(port)}, {"state", state}, {"note", note}, {"login", login}, {"adopted", adopted},
            {"since", QString(state) == "running" ? double(QDateTime::currentSecsSinceEpoch() - 7300) : 0}, {"settings", QJsonArray{"API_URL"}}};
    }
    static QJsonObject found(const char *key, const char *name, const char *kind, const char *label, int port, bool running, bool can, const char *verdict = nullptr, const char *why = "")
    {
        QJsonObject o{{"key", key}, {"name", name}, {"what", kind}, {"label", label}, {"port", port}, {"running", running}, {"can_adopt", can},
            {"folder", "/srv/found"}, {"command", "php -S localhost:8799"}, {"why_not", can ? "" : "It is not a server you develop with."}, {"check", QJsonValue()}, {"icon", QJsonValue()}};
        if (verdict)
            o["check"] = QJsonObject{{"verdict", verdict}, {"text", QString(verdict) == "safe" ? "Safe" : "Will lose data"}, {"reasons", QJsonArray{why}}, {"notes", QJsonArray()}};
        return o;
    }
    static QPushButton *button(QWidget *in, const QString &text)
    {
        for (auto *b : in->findChildren<QPushButton *>())
            if (b->accessibleName() == text || (b->accessibleName().isEmpty() && b->text() == text))
                return b;
        return nullptr;
    }
    void shot(QWidget *w, const QString &name)
    {
        const QString to = qEnvironmentVariable("SHOTS");
        if (!to.isEmpty()) {
            QTest::qWait(250);
            w->grab().save(to + "/" + name + ".png");
        }
    }
    // Presses a button in the next dialog that opens.
    void answer(const QString &text, QString *said = nullptr)
    {
        auto *t = new QTimer(this);
        connect(t, &QTimer::timeout, this, [=, this] {
            auto *d = QApplication::activeModalWidget();
            if (!d)
                return;
            t->stop();
            t->deleteLater();
            shot(d, "dialog-" + QString(text).replace(' ', '-').toLower());
            if (auto *m = qobject_cast<QMessageBox *>(d); m && m->button(QMessageBox::Cancel)) {
                auto *cancel = qobject_cast<QPushButton *>(m->button(QMessageBox::Cancel));
                enterIsSafe = enterIsSafe && cancel->isDefault() && cancel->hasFocus();
            }
            if (auto *list = d->findChild<QTreeWidget *>()) {
                offered.clear();
                for (int n = 0; n < list->topLevelItemCount(); ++n)
                    offered << list->topLevelItem(n)->text(0);
            }
            if (auto *m = qobject_cast<QMessageBox *>(d); m && said)
                *said = m->text() + "|" + m->informativeText();
            for (auto *b : d->findChildren<QPushButton *>())
                if (b->text().remove('&') == text)
                    return b->click();
            d->close();
            QFAIL("no such button");
        });
        t->start(30);
    }

private slots:
    void initTestCase()
    {
        QCoreApplication::setApplicationName("traytya-window-test");
        QSettings().clear();
        qputenv("TRAYTYA_ENGINE", FAKE_ENGINE);
        qputenv("FAKE", dir.path().toUtf8());
        QJsonObject all;
        all["servers"] = QJsonArray{server("shop", "Shop Website", "running", 4331, true), server("blog", "Blog", "stopped", 5173, false),
            server("api", "Orders API", "running", 8000, true, "", true), server("game", "Arcade", "crashed", 8791, false, "Stopped by itself (code 1)")};
        QJsonArray live{found("container:db", "shop-db-1", "container", "Container", 3307, true, true), found("port:6463", "Discord", "application", "Application", 6463, true, false),
            found("container:helper", "helper", "quiet_container", "Container", 0, true, true),
            found("port:631", "cupsd", "system", "System", 631, true, false)};
        all["found"] = live;
        put("overview", QJsonDocument(all).toJson(QJsonDocument::Compact));
        live << found("port:9001", "Old preview", "dev_server", "Dev server", 9001, true, true, "loses_data", "Its database is a temporary one in /tmp/x.")
             << found("project:/srv/found#preview", "Poster Page", "dev_server", "Dev server", 8799, false, true)
             << found("project:/srv/shop#dev", "Shop again", "dev_server", "Dev server", 4331, false, true);
        all["found"] = live;
        put("scan", QJsonDocument(all).toJson(QJsonDocument::Compact));
        put("log.txt", "one\ntwo\nthree <b>bold</b>\nfour\nfive\n");
        QByteArray log;
        const QList<QPair<int, const char *>> lines{{0, "Started Shop Website"}, {5, "http://localhost:4331/#contact"}, {261, "[200]: GET /"},
            {269, "TypeError: cart is undefined"}, {397, "[200]: POST /api/order"}};
        for (const auto &[at, text] : lines)
            log += QJsonDocument(QJsonObject{{"at", (1798457201.0 + at) * 1e6}, {"text", text}}).toJson(QJsonDocument::Compact) + '\n';
        put("log.json", log);
    }
    // Enter must never be what loses data.
    void cleanup() { QVERIFY(enterIsSafe); }
    void init()
    {
        QFile::remove(dir.filePath("asked"));
        put("check", "{\"verdict\":\"safe\",\"text\":\"Safe\",\"reasons\":[],\"notes\":[]}");
    }

    void showsEverything()
    {
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        auto *t = w.findChild<ServerTable *>();
        QTRY_COMPARE(s.items().size(), 10); // The project on a port already in use is left out.
        QCOMPARE(t->current(), "shop");
        QCOMPARE(s.running(), 2);
        QTRY_VERIFY(w.findChild<QPlainTextEdit *>()->toPlainText().contains("POST /api/order"));
        QVERIFY(button(&w, "Stop Shop Website"));
        QVERIFY(button(&w, "Start Blog"));
        QVERIFY(button(&w, "Add Poster Page"));
        QVERIFY(!button(&w, "Take over Discord"));
        QCOMPARE(s.find("container:helper")->group, Item::Quiet);
        shot(&w, "below");
        t->choose("port:6463");
        QTRY_VERIFY(w.findChild<QPlainTextEdit *>()->toPlainText().contains("no log to show"));
        t->choose("game");
        auto *move = w.findChild<LogPane *>()->findChild<QToolButton *>();
        w.resize(1300, 720);
        move->click();
        QCOMPARE(w.findChild<QSplitter *>()->orientation(), Qt::Horizontal);
        QTRY_VERIFY(w.findChild<QPlainTextEdit *>()->toPlainText().contains("GET /"));
        w.findChild<LogPane *>()->findChild<QLineEdit *>()->setText("get");
        QCOMPARE(w.findChild<QPlainTextEdit *>()->extraSelections().size(), 1);
        shot(&w, "side");
        move->click();
    }

    void startsAndStops()
    {
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        QTRY_VERIFY(button(&w, "Start Blog"));
        button(&w, "Start Blog")->click();
        QTRY_VERIFY(asked().contains("start blog --wait 90"));
        button(&w, "Stop Shop Website")->click();
        QTRY_VERIFY(asked().contains("stop shop"));
        QVERIFY(asked().contains("check shop"));
        QTRY_VERIFY(s.busy("shop").isEmpty());
    }

    void asksBeforeLosingData()
    {
        put("check", "{\"verdict\":\"loses_data\",\"text\":\"Will lose data\",\"reasons\":[\"Its database is a temporary one.\"],\"notes\":[]}");
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        QTRY_VERIFY(button(&w, "Stop Shop Website"));
        QString said;
        answer("Cancel", &said);
        button(&w, "Stop Shop Website")->click();
        QTRY_VERIFY(!said.isEmpty());
        QVERIFY(said.contains("temporary"));
        QTest::qWait(200);
        QVERIFY(!asked().contains("stop shop"));
        answer("Stop anyway");
        button(&w, "Stop Shop Website")->click();
        QTRY_VERIFY(asked().contains("stop shop"));
    }

    // One that was taken over may only be restarted unasked when that is known to be safe.
    void asksWhenItCannotTell()
    {
        put("check", "{\"verdict\":\"check\",\"text\":\"Needs you to check\",\"reasons\":[\"It does not answer.\"],\"notes\":[]}");
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        QTRY_VERIFY(s.find("api"));
        QString said;
        answer("Cancel", &said);
        s.restart("api");
        QTRY_VERIFY(!said.isEmpty());
        QTest::qWait(100);
        QVERIFY(asked().filter("restart").isEmpty());
    }

    void loginSwitch()
    {
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        QTRY_VERIFY(button(&w, "Start Blog"));
        for (auto *b : w.findChildren<QAbstractButton *>())
            if (b->accessibleName() == "Start Blog at login")
                b->click();
        QTRY_VERIFY(asked().contains("login blog on"));
    }

    void takesOverOnlyWhatWasChosen()
    {
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        QTRY_VERIFY(s.find("port:9001"));
        answer("Take over");
        s.chooseTakeOver("port:9001");
        QTRY_VERIFY(asked().contains("adopt port:9001"));
        QTRY_VERIFY(!s.scanning());
        answer("Cancel");
        s.chooseTakeOver();
        QTest::qWait(600);
        QCOMPARE(asked().filter("adopt").size(), 1);
        QVERIFY(offered.join('|').contains("shop-db-1"));
        QVERIFY(!offered.join('|').contains("helper")); // Only when it is picked by itself.
        answer("Take over");
        s.chooseTakeOver("container:helper");
        QTRY_VERIFY(asked().contains("adopt container:helper"));
    }

    void editKeepsWhatItHas()
    {
        Servers s;
        s.scan();
        QTRY_VERIFY(s.find("shop"));
        EditDialog d(*s.find("shop"), true, nullptr);
        const QJsonObject f = d.form();
        QCOMPARE(f["id"].toString(), "shop");
        QCOMPARE(f["port"].toInt(), 4331);
        QCOMPARE(f["url"].toString(), "");
        QVERIFY(!f.contains("icon"));
        d.show();
        shot(&d, "edit");
        EditDialog n(Item(), false, nullptr);
        QVERIFY(!button(&n, "Add server")->isEnabled());
        n.show();
        shot(&n, "add");
    }

    void showsWhyItFailed()
    {
        put("fail-start", "Port 5173 is already used by <b>Blog 2</b>.\n");
        Servers s;
        MainWindow w(&s, &menu);
        w.raiseIt();
        QTRY_VERIFY(s.find("blog"));
        QString said;
        answer("Close", &said);
        s.start("blog");
        QTRY_VERIFY(said.contains("already used by <b>Blog 2</b>"));
        QFile::remove(dir.filePath("fail-start"));
        QTRY_VERIFY(s.busy("blog").isEmpty());
    }

    // A link inside an SVG may be written as `href` or `xlink:href`.
    void newerSvgKeepsItsColours()
    {
        put("new.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><defs><linearGradient id=\"a\"><stop offset=\"0\" stop-color=\"#f00\"/>"
                       "<stop offset=\"1\" stop-color=\"#f00\"/></linearGradient><linearGradient id=\"b\" href=\"#a\"/></defs>"
                       "<rect width=\"10\" height=\"10\" fill=\"url(#b)\"/></svg>");
        QCOMPARE(bits::icon(dir.filePath("new.svg"), "x").pixmap(22, 22).toImage().pixelColor(11, 11), QColor(255, 0, 0));
    }

    void panelWorks()
    {
        Servers s;
        s.scan();
        QTRY_VERIFY(s.find("shop"));
        Panel p(&s);
        p.toggle();
        QVERIFY(p.isVisible());
        QTRY_VERIFY(p.height() > 200);
        for (auto *sw : p.findChildren<QAbstractButton *>())
            if (sw->accessibleName() == "Start Blog")
                sw->click();
        QTRY_VERIFY(asked().contains("start blog --wait 90"));
        QTRY_VERIFY(s.busy("blog").isEmpty());
        QWidget *card = nullptr;
        for (auto *l : p.findChildren<QLabel *>("name"))
            if (l->text() == "Shop Website")
                card = l->parentWidget();
        QVERIFY(card);
        QTest::mouseClick(card, Qt::LeftButton, {}, {60, 12});
        QTRY_VERIFY(p.findChild<QLabel *>("lines") && p.findChild<QLabel *>("lines")->text().contains("three <b>bold</b>"));
        shot(&p, "panel");
        p.toggle();
        QVERIFY(!p.isVisible());
    }
};
QTEST_MAIN(WindowTest)
#include "window_test.moc"
