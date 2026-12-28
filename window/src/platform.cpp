#include "platform.h"
#include <QApplication>
#include <QDir>
#include <QFile>
#include <QSaveFile>
#include <QScreen>
#include <QStandardPaths>
#include <QWidget>
#include <QWindow>
#ifdef HAVE_LAYER_SHELL
#include <LayerShellQt/window.h>
#endif

#ifdef Q_OS_WIN
#error "TrayTya's window has no Windows part yet: see platform.h for what it needs."
#endif

QString platform::channel()
{
    // Only this person's own programs can open files in this folder.
    return QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation) + "/traytya-window";
}

static QString entry()
{
    return QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/autostart/traytya-window.desktop";
}

bool platform::atLogin() { return QFile::exists(entry()); }

bool platform::setAtLogin(bool on)
{
    if (!on)
        return !QFile::exists(entry()) || QFile::remove(entry());
    // Inside an AppImage the program's own path is gone after it closes; the file itself stays.
    QString path = qEnvironmentVariable("APPIMAGE", QCoreApplication::applicationFilePath());
    for (const char *c : {"\\", "\"", "`", "$"})
        path.replace(c, QString("\\") + c);
    path.replace("\\", "\\\\").replace("%", "%%");
    QDir().mkpath(QFileInfo(entry()).path());
    QSaveFile f(entry());
    if (!f.open(QIODevice::WriteOnly))
        return false;
    f.write(QString("[Desktop Entry]\nType=Application\nName=TrayTya\nComment=Your servers, in the tray\n"
                    "Exec=\"%1\" --tray\nIcon=traytya\nTerminal=false\n").arg(path).toUtf8());
    return f.commit();
}

void platform::placePanel(QWidget *panel, const QPoint &near)
{
    constexpr int gap = 8;
#ifdef HAVE_LAYER_SHELL
    if (QGuiApplication::platformName().startsWith("wayland") && !qEnvironmentVariable("XDG_CURRENT_DESKTOP").contains("GNOME")) {
        panel->winId();
        if (auto *l = LayerShellQt::Window::get(panel->windowHandle())) {
            using W = LayerShellQt::Window;
            l->setLayer(W::LayerTop);
            l->setAnchors(W::Anchors(W::AnchorBottom | W::AnchorRight));
            l->setMargins({gap, gap, gap, gap});
            l->setKeyboardInteractivity(W::KeyboardInteractivityOnDemand);
            l->setScope("traytya");
        }
        return;
    }
#endif
    // On X11 the pointer has just clicked the tray, so the nearest corner is the right one.
    const QScreen *s = QGuiApplication::screenAt(near);
    const QRect area = (s ? s : QGuiApplication::primaryScreen())->availableGeometry().adjusted(gap, gap, -gap, -gap);
    QRect r(QPoint(), panel->size());
    r.moveCenter(near);
    r.moveLeft(qBound(area.left(), r.left(), qMax(area.left(), area.right() - r.width() + 1)));
    near.y() < area.center().y() ? r.moveTop(area.top()) : r.moveBottom(area.bottom());
    panel->move(r.topLeft());
}
