#pragma once
#include <QProcess>
#include <functional>

// The window decides nothing about servers itself: it asks the `traytya` program and shows the answer.
namespace engine {
using Done = std::function<void(bool ok, const QByteArray &out, const QString &error)>;
QString program();
// `done` is not called when `owner` has gone by then.
void run(QObject *owner, const QStringList &args, Done done, const QByteArray &input = {});
}
