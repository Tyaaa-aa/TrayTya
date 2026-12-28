#include "bits.h"
#include "mainwindow.h"
#include "panel.h"
#include "platform.h"
#include "servers.h"
#include <QApplication>
#include <QLocalServer>
#include <QLocalSocket>
#include <QMenu>
#include <QSettings>
#include <QSystemTrayIcon>
#include <QTimer>

// Opening TrayTya a second time only brings up the window that is already there.
static bool tellTheOther(bool quietly)
{
    QLocalSocket s;
    s.connectToServer(platform::channel());
    if (!s.waitForConnected(500))
        return false;
    // The token lets the other window come to the front on Wayland.
    s.write(quietly ? QByteArray("quiet") : "show " + qgetenv("XDG_ACTIVATION_TOKEN"));
    s.waitForBytesWritten(500);
    s.disconnectFromServer();
    return true;
}

int main(int argc, char **argv)
{
    QApplication app(argc, argv);
    app.setApplicationName("traytya");
    app.setApplicationDisplayName("TrayTya");
    app.setDesktopFileName("traytya");
    app.setWindowIcon(QIcon::fromTheme("traytya", QIcon(":/traytya-256.png")));
    const bool quietly = app.arguments().contains("--tray");
    if (tellTheOther(quietly))
        return 0;
    QLocalServer door;
    door.setSocketOptions(QLocalServer::UserAccessOption);
    QLocalServer::removeServer(platform::channel());
    door.listen(platform::channel());

    Servers servers;
    QMenu menu;
    MainWindow window(&servers, &menu);
    Panel panel(&servers);
    QSystemTrayIcon tray;
    const bool hasTray = QSystemTrayIcon::isSystemTrayAvailable();
    app.setQuitOnLastWindowClosed(false);

    QMenu more;
    auto *openWindow = more.addAction("Open window", &window, [&] { window.raiseIt(); });
    more.addSeparator();
    // Filled each time it opens, because the servers may have changed.
    QObject::connect(&more, &QMenu::aboutToShow, &more, [&] {
        const auto old = more.findChildren<QAction *>("server", Qt::FindDirectChildrenOnly);
        for (QAction *a : old)
            delete a;
        QAction *before = more.actions().at(more.actions().indexOf(openWindow) + 1);
        QAction *line = new QAction(&more);
        line->setObjectName("server");
        line->setSeparator(true);
        more.insertAction(before, line);
        for (const Item &i : servers.items()) {
            if (i.group != Item::Mine || i.action().isEmpty())
                continue;
            auto *a = new QAction(i.action() + " " + QString(i.name).replace("&", "&&"), &more);
            a->setObjectName("server");
            a->setEnabled(servers.busy(i.key).isEmpty());
            QObject::connect(a, &QAction::triggered, &servers, [&servers, key = i.key] { servers.act(key); });
            more.insertAction(before, a);
        }
    });
    auto shared = [&](QMenu &m) {
        auto *login = m.addAction("Show in the tray when I log in");
        login->setCheckable(true);
        QObject::connect(&m, &QMenu::aboutToShow, login, [login] { login->setChecked(platform::atLogin()); });
        QObject::connect(login, &QAction::triggered, login, [login](bool on) { login->setChecked(platform::setAtLogin(on) ? on : !on); });
        m.addAction("Quit (servers keep running)", &app, &QApplication::quit);
    };
    shared(more);
    shared(menu);

    auto paintTray = [&] {
        const int on = servers.running();
        tray.setIcon(bits::tray(on > 0, app.palette()));
        tray.setToolTip(on ? QString("TrayTya: %1 running").arg(on) : QString("TrayTya: nothing running"));
    };
    paintTray();
    QObject::connect(&servers, &Servers::changed, &tray, paintTray);
    QObject::connect(&tray, &QSystemTrayIcon::activated, &panel, [&](QSystemTrayIcon::ActivationReason r) {
        if (r == QSystemTrayIcon::Trigger)
            panel.toggle();
    });
    QObject::connect(&panel, &Panel::windowAsked, &window, &MainWindow::raiseIt);
    QObject::connect(&window, &MainWindow::closed, &app, [&] {
        if (!hasTray)
            return app.quit();
        QSettings set;
        if (!set.value("toldAboutTray").toBool()) {
            set.setValue("toldAboutTray", true);
            tray.showMessage("TrayTya is still in the tray", "Your servers keep running. Click its icon to see them.", app.windowIcon());
        }
    });
    if (hasTray) {
        tray.setContextMenu(&more);
        tray.show();
    }

    QObject::connect(&door, &QLocalServer::newConnection, &window, [&] {
        while (QLocalSocket *s = door.nextPendingConnection()) {
            QObject::connect(s, &QLocalSocket::disconnected, s, &QObject::deleteLater);
            auto read = [&window, s] {
                const QByteArray said = s->readAll();
                if (!said.startsWith("show"))
                    return;
                if (const QByteArray token = said.mid(5); !token.isEmpty())
                    qputenv("XDG_ACTIVATION_TOKEN", token);
                window.raiseIt();
            };
            QObject::connect(s, &QLocalSocket::readyRead, &window, read);
            if (s->bytesAvailable())
                read();
        }
    });

    // Often while someone looks, seldom when only the tray icon depends on it.
    QTimer clock;
    int idle = 0;
    QObject::connect(&clock, &QTimer::timeout, &servers, [&] {
        const bool seen = panel.isVisible() || (window.isVisible() && !window.isMinimized());
        if (seen || ++idle >= 8) {
            idle = 0;
            servers.refresh();
        }
    });
    clock.start(2000);

    if (quietly && hasTray)
        servers.refresh();
    else
        window.raiseIt();
    return app.exec();
}
