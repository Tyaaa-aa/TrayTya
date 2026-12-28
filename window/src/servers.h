#pragma once
#include <QDateTime>
#include <QHash>
#include <QIcon>
#include <QJsonObject>
#include <QObject>
#include <QSet>

// One row: a registered server, or something found on this computer.
struct Item {
    enum State { Stopped, Starting, Running, Stopping, Crashed, Elsewhere };
    enum Group { Mine, Found, Quiet };
    QString key; // The id of a registered server, or the key of something found.
    QString name, what, url, note, command, folder;
    Group group = Mine;
    State state = Stopped;
    int port = 0;
    bool login = false, adopted = false, canAdopt = false, container = false;
    QString takeOver, whyNot, verdict, verdictText;
    QStringList reasons, notes;
    QIcon icon;
    QJsonObject raw;
    qint64 since = 0;

    bool up() const { return state == Running || state == Starting || state == Elsewhere; }
    // One that TrayTya started itself is stopped first; the others just go on without TrayTya.
    bool removable() const { return !(up() || state == Stopping) || adopted || container || state == Elsewhere; }
    QString address() const;
    QString stateText() const;
    // What its button says; empty when there is nothing to do.
    QString action() const;
};

// Everything the windows show, and everything their buttons do.
class Servers : public QObject
{
    Q_OBJECT
public:
    explicit Servers(QObject *parent = nullptr);
    const QList<Item> &items() const { return m_items; }
    const Item *find(const QString &key) const;
    int running() const;
    bool loaded() const { return m_loaded; }
    bool scanning() const { return m_scanning; }
    QString problem() const { return m_problem; }
    QString busy(const QString &key) const { return m_busy.value(key); }

    void refresh();
    void scan(std::function<void()> then = {});

    // What the row's own button does.
    void act(const QString &key);
    void start(const QString &key);
    void stop(const QString &key);
    void restart(const QString &key);
    void setLogin(const QString &key, bool on);
    void open(const QString &key);
    void edit(const QString &key); // An empty key adds a new one.
    void remove(const QString &key);
    void chooseTakeOver(const QString &only = {});

signals:
    void changed();
    void select(const QString &key);

private:
    void rebuild();
    void work(const QString &key, const QString &doing, const QStringList &args, std::function<void()> then = {});
    void askFirst(const QString &key, const QString &verb, std::function<void(bool warned)> go);
    void fail(const QString &title, const QString &text);

    QList<Item> m_items;
    QJsonObject m_overview;
    QHash<QString, QJsonObject> m_checked; // From the last full scan, by key.
    QList<QJsonObject> m_projects;
    QHash<QString, QString> m_busy;
    QHash<QString, QIcon> m_icons;
    QString m_problem;
    bool m_loaded = false, m_refreshing = false, m_again = false, m_scanning = false;
    QList<std::function<void()>> m_afterScan;
};
