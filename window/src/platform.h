#pragma once
#include <QPoint>
#include <QString>

class QWidget;

// The few things that differ between systems. Everything else in the window is plain Qt.
namespace platform {
// A name for the channel that keeps one window per person.
QString channel();
bool atLogin();
bool setAtLogin(bool on);
// Puts the tray panel in the corner by the tray. `near` is where the pointer was.
void placePanel(QWidget *panel, const QPoint &near);
}
