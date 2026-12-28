#include "engine.h"
#include <QCoreApplication>
#include <QFileInfo>
#include <QPointer>
#include <QStandardPaths>

QString engine::program()
{
    static const QString found = [] {
        const QString set = qEnvironmentVariable("TRAYTYA_ENGINE");
        if (!set.isEmpty())
            return set;
        // Beside this program first, so that the two always belong together.
        const QString beside = QStandardPaths::findExecutable("traytya", {QCoreApplication::applicationDirPath()});
        return beside.isEmpty() ? QStandardPaths::findExecutable("traytya") : beside;
    }();
    return found;
}

void engine::run(QObject *owner, const QStringList &args, Done done, const QByteArray &input)
{
    // Not a child of `owner`: a start or a stop must finish even when a window closes.
    auto *p = new QProcess(qApp);
    const QPointer<QObject> who(owner);
    auto finish = [p, who, done](bool ok, const QString &error) {
        const QByteArray out = p->readAllStandardOutput();
        p->deleteLater();
        if (who)
            done(ok, out, error);
    };
    QObject::connect(p, &QProcess::finished, p, [p, finish](int code, QProcess::ExitStatus how) {
        const bool ok = how == QProcess::NormalExit && code == 0;
        QString error = QString::fromUtf8(p->readAllStandardError()).trimmed();
        if (!ok && error.isEmpty())
            error = "TrayTya's engine stopped without saying why.";
        finish(ok, ok ? QString() : error);
    });
    QObject::connect(p, &QProcess::errorOccurred, p, [finish](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart)
            finish(false, "The program `traytya` is missing. Install TrayTya again.");
    });
    p->start(program().isEmpty() ? QString("traytya") : program(), args);
    p->write(input);
    p->closeWriteChannel();
}
