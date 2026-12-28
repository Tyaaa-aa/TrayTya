#include "servers.h"
#include "bits.h"
#include "dialogs.h"
#include "engine.h"
#include <QApplication>
#include <QDesktopServices>
#include <QJsonArray>
#include <QJsonDocument>
#include <QLabel>
#include <QMessageBox>
#include <QPushButton>
#include <QUrl>

static QString ago(qint64 since)
{
    const qint64 s = QDateTime::currentSecsSinceEpoch() - since;
    if (since <= 0)
        return {};
    if (s < 60)
        return "just now";
    if (s < 3600)
        return QString("%1 min").arg(s / 60);
    if (s < 86400)
        return QString("%1 h").arg(s / 3600);
    return s < 2 * 86400 ? QString("1 day") : QString("%1 days").arg(s / 86400);
}

QString Item::address() const
{
    if (!url.isEmpty()) {
        const QUrl u(url);
        const QString path = u.path().size() > 1 ? u.path() : QString();
        return u.host() + (u.port() > 0 ? ":" + QString::number(u.port()) : QString()) + path;
    }
    return port ? QString("port %1").arg(port) : QString();
}

QString Item::stateText() const
{
    const QString time = ago(since);
    switch (state) {
    case Running: return time.isEmpty() ? QString("Running") : "Running, " + time;
    case Elsewhere: return "Running, started elsewhere";
    case Starting: return "Starting";
    case Stopping: return "Stopping";
    case Crashed: return note.isEmpty() ? QString("Stopped by itself") : note;
    case Stopped: return group == Mine ? "Stopped" : "Not running, set up in project";
    }
    return {};
}

QString Item::action() const
{
    if (group != Mine)
        return !canAdopt ? QString() : state == Stopped ? "Add" : "Take over";
    if (state == Elsewhere)
        return takeOver.isEmpty() ? QString() : "Take over";
    return up() || state == Stopping ? "Stop" : "Start";
}

static QStringList texts(const QJsonValue &v)
{
    QStringList out;
    for (const auto &t : v.toArray())
        out << t.toString();
    return out;
}

static void readCheck(Item &i, const QJsonObject &c)
{
    i.verdict = c["verdict"].toString();
    i.verdictText = c["text"].toString();
    i.reasons = texts(c["reasons"]);
    i.notes = texts(c["notes"]);
}

static Item read(const QJsonObject &o, bool mine)
{
    Item i;
    i.raw = o;
    i.key = o[mine ? "id" : "key"].toString();
    i.name = o["name"].toString();
    i.what = o[mine ? "what" : "label"].toString();
    i.url = o["url"].toString();
    i.port = o["port"].toInt();
    i.command = o["command"].toString();
    i.folder = o["folder"].toString();
    i.since = qint64(o["since"].toDouble());
    i.container = i.what == "Container";
    if (mine) {
        static const QHash<QString, Item::State> states{{"stopped", Item::Stopped}, {"starting", Item::Starting},
            {"running", Item::Running}, {"stopping", Item::Stopping}, {"crashed", Item::Crashed}, {"elsewhere", Item::Elsewhere}};
        i.state = states.value(o["state"].toString(), Item::Stopped);
        i.note = o["note"].toString();
        i.login = o["login"].toBool();
        i.adopted = o["adopted"].toBool();
        i.takeOver = o["take_over"].toString();
    } else {
        const QString kind = o["what"].toString();
        i.group = kind == "system" || kind == "claude" || kind == "quiet_container" ? Item::Quiet : Item::Found;
        i.state = o["running"].toBool() ? Item::Running : Item::Stopped;
        i.canAdopt = o["can_adopt"].toBool();
        i.whyNot = o["why_not"].toString();
        readCheck(i, o["check"].toObject());
    }
    return i;
}

Servers::Servers(QObject *parent) : QObject(parent) {}

const Item *Servers::find(const QString &key) const
{
    for (const Item &i : m_items)
        if (i.key == key)
            return &i;
    return nullptr;
}

int Servers::running() const
{
    return int(std::count_if(m_items.begin(), m_items.end(), [](const Item &i) { return i.group == Item::Mine && i.up(); }));
}

void Servers::refresh()
{
    if (m_refreshing) {
        m_again = true;
        return;
    }
    m_refreshing = true;
    engine::run(this, {"overview"}, [this](bool ok, const QByteArray &out, const QString &error) {
        m_refreshing = false;
        m_problem = ok ? QString() : error;
        if (ok)
            m_overview = QJsonDocument::fromJson(out).object();
        m_loaded = true;
        rebuild();
        if (std::exchange(m_again, false))
            refresh();
    });
}

void Servers::scan(std::function<void()> then)
{
    if (then)
        m_afterScan << then;
    if (m_scanning)
        return;
    m_scanning = true;
    emit changed();
    engine::run(this, {"scan", "--json"}, [this](bool ok, const QByteArray &out, const QString &error) {
        m_scanning = false;
        m_problem = ok ? QString() : error;
        if (ok) {
            m_overview = QJsonDocument::fromJson(out).object();
            m_checked.clear();
            m_projects.clear();
            QJsonArray live;
            for (const auto &v : m_overview["found"].toArray()) {
                const QJsonObject o = v.toObject();
                m_checked.insert(o["key"].toString(), o);
                if (o["running"].toBool())
                    live << o;
                else
                    m_projects << o;
            }
            m_overview["found"] = live;
        }
        m_loaded = true;
        rebuild();
        for (const auto &f : std::exchange(m_afterScan, {}))
            if (ok)
                f();
    });
}

void Servers::rebuild()
{
    m_items.clear();
    QSet<int> ports;
    auto icon = [this](const Item &i, const QString &from) {
        const QString id = from + "\n" + i.name;
        if (!m_icons.contains(id))
            m_icons.insert(id, bits::icon(from, i.name));
        return m_icons.value(id);
    };
    for (const auto &v : m_overview["servers"].toArray()) {
        Item i = read(v.toObject(), true);
        i.icon = icon(i, i.raw["icon"].toString());
        ports << i.port;
        m_items << i;
    }
    auto found = [&](QJsonObject o) {
        const QJsonObject c = m_checked.value(o["key"].toString());
        if (o["check"].isNull() && o["since"] == c["since"])
            o["check"] = c["check"];
        if (o["icon"].isNull())
            o["icon"] = c["icon"];
        Item i = read(o, false);
        i.icon = icon(i, o["icon"].toString());
        ports << i.port;
        m_items << i;
    };
    for (const auto &v : m_overview["found"].toArray())
        found(v.toObject());
    for (const auto &o : std::as_const(m_projects))
        if (!o["port"].toInt() || !ports.contains(o["port"].toInt()))
            found(o);
    std::stable_sort(m_items.begin(), m_items.end(), [](const Item &a, const Item &b) { return a.group < b.group; });
    emit changed();
}

// Names and messages come from other programs, so they are never read as formatted text.
static void plain(QMessageBox &box, const QString &text)
{
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
    // KDE would put its own box in place of this one, and that ignores which button Enter presses.
    box.setOption(QMessageBox::Option::DontUseNativeDialog);
#endif
    box.setTextFormat(Qt::PlainText);
    box.setInformativeText(text);
    for (QLabel *l : box.findChildren<QLabel *>())
        if (l->objectName() == "qt_msgbox_informativelabel")
            l->setTextFormat(Qt::PlainText);
}

// Enter always means Cancel here, wherever the focus is: `risky` needs a click or the space bar.
static void askSafely(QMessageBox &box, QPushButton *risky)
{
    auto *cancel = qobject_cast<QPushButton *>(box.button(QMessageBox::Cancel));
    risky->setAutoDefault(false);
    box.setDefaultButton(cancel);
    box.exec();
}

void Servers::fail(const QString &title, const QString &text)
{
    auto *box = new QMessageBox(QMessageBox::Warning, "TrayTya", title, QMessageBox::Close, QApplication::activeWindow());
    plain(*box, text);
    box->setAttribute(Qt::WA_DeleteOnClose);
    box->open();
}

void Servers::work(const QString &key, const QString &doing, const QStringList &args, std::function<void()> then)
{
    m_busy[key] = doing;
    emit changed();
    const Item *i = find(key);
    const QString name = i ? i->name : key;
    engine::run(this, args, [this, key, name, then](bool ok, const QByteArray &, const QString &error) {
        m_busy.remove(key);
        if (!ok)
            fail(name, error);
        else if (then)
            then();
        refresh();
    });
}

// Before anything that ends a running server: is it in the middle of something, or would data go with it?
void Servers::askFirst(const QString &key, const QString &verb, std::function<void(bool)> go)
{
    const Item *i = find(key);
    if (!i || !i->up() || i->container)
        return go(false);
    m_busy[key] = "Checking";
    emit changed();
    const QString name = i->name;
    const bool strict = verb == "Restart" && i->adopted;
    engine::run(this, {"check", key}, [=, this](bool ok, const QByteArray &out, const QString &) {
        m_busy.remove(key);
        emit changed();
        Item c;
        if (ok)
            readCheck(c, QJsonDocument::fromJson(out).object());
        const bool harm = c.verdict == "busy" || c.verdict == "loses_data" || (strict && c.verdict != "safe");
        if (!harm)
            return go(false);
        QMessageBox box(QMessageBox::Warning, "TrayTya", QString("%1 %2?").arg(verb, name), QMessageBox::Cancel, QApplication::activeWindow());
        const QString why = c.verdictText.isEmpty() ? QString("It could not be checked.") : c.verdictText + ". " + c.reasons.join(" ");
        plain(box, why);
        auto *yes = box.addButton(verb + " anyway", QMessageBox::DestructiveRole);
        askSafely(box, yes);
        if (box.clickedButton() == yes)
            go(true);
    });
}

void Servers::act(const QString &key)
{
    const Item *i = find(key);
    if (!i || m_busy.contains(key))
        return;
    const QString a = i->action();
    if (a == "Start")
        start(key);
    else if (a == "Stop")
        stop(key);
    else if (a == "Add")
        edit(key);
    else if (a == "Take over")
        chooseTakeOver(key);
}

void Servers::start(const QString &key)
{
    work(key, "Starting", {"start", key, "--wait", "90"});
}

void Servers::stop(const QString &key)
{
    askFirst(key, "Stop", [=, this](bool) { work(key, "Stopping", {"stop", key}); });
}

void Servers::restart(const QString &key)
{
    askFirst(key, "Restart", [=, this](bool warned) {
        QStringList args{"restart", key, "--wait", "90"};
        if (warned)
            args << "--anyway";
        work(key, "Restarting", args);
    });
}

void Servers::setLogin(const QString &key, bool on)
{
    work(key, "Saving", {"login", key, on ? "on" : "off"});
}

void Servers::open(const QString &key)
{
    const Item *i = find(key);
    const QUrl url(i ? i->url : QString());
    // Never a file or another program's link: the address may come from a project's own files.
    if (url.scheme() == "http" || url.scheme() == "https")
        QDesktopServices::openUrl(url);
}

void Servers::edit(const QString &key)
{
    const Item *i = find(key);
    EditDialog d(i ? *i : Item(), !key.isEmpty() && i && i->group == Item::Mine, QApplication::activeWindow());
    if (d.exec() != QDialog::Accepted)
        return;
    const bool startNow = d.startNow();
    engine::run(this, {"save"}, [=, this](bool ok, const QByteArray &out, const QString &error) {
        if (!ok)
            return fail("It was not saved", error);
        const QString id = QJsonDocument::fromJson(out).object()["id"].toString();
        emit select(id);
        if (startNow)
            start(id);
        scan();
    }, QJsonDocument(d.form()).toJson());
}

void Servers::remove(const QString &key)
{
    const Item *i = find(key);
    if (!i || i->group != Item::Mine)
        return;
    QMessageBox box(QMessageBox::Question, "TrayTya", QString("Remove %1 from TrayTya?").arg(i->name), QMessageBox::Cancel, QApplication::activeWindow());
    plain(box, QString(i->up() ? "It keeps running, but without TrayTya. " : "") + "Its files stay as they are.");
    auto *yes = box.addButton("Remove", QMessageBox::DestructiveRole);
    askSafely(box, yes);
    if (box.clickedButton() == yes)
        work(key, "Removing", {"remove", key}, [this] { scan(); });
}

void Servers::chooseTakeOver(const QString &only)
{
    // The checks can be old by now, so look again first.
    scan([=, this] {
        QList<Item> list;
        const Item *mine = only.isEmpty() ? nullptr : find(only);
        const QString key = mine && mine->group == Item::Mine ? mine->takeOver : only;
        for (const Item &i : std::as_const(m_items))
            if (i.canAdopt && i.state == Item::Running && (only.isEmpty() ? i.group == Item::Found : i.group != Item::Mine && i.key == key))
                list << i;
        if (list.isEmpty() && !key.isEmpty() && mine && mine->group == Item::Mine) {
            Item i = *mine;
            i.key = key;
            list << i;
        }
        if (list.isEmpty())
            return fail("Nothing to take over", only.isEmpty() ? "Every server that is running here is already in TrayTya, or can't be taken over." : "It is not running any more.");
        TakeOverDialog d(list, QApplication::activeWindow());
        if (d.exec() != QDialog::Accepted || d.chosen().isEmpty())
            return;
        const QStringList keys = d.chosen();
        for (const QString &k : keys)
            m_busy[k] = "Taking over";
        emit changed();
        engine::run(this, QStringList{"adopt"} + keys, [=, this](bool ok, const QByteArray &out, const QString &error) {
            for (const QString &k : keys)
                m_busy.remove(k);
            if (!ok)
                fail("Not everything was taken over", error);
            const QString first = QString::fromUtf8(out).section('\n', 0, 0);
            if (!first.isEmpty())
                emit select(first);
            scan();
        });
    });
}
