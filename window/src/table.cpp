#include "table.h"
#include "bits.h"
#include <QHBoxLayout>
#include <QHeaderView>
#include <QLabel>
#include <QMenu>
#include <QPushButton>
#include <QScrollBar>

enum Column { NameCol, WhatCol, AddressCol, StateCol, LoginCol, ActionCol };
constexpr int Row = 36;

static QWidget *middle(QWidget *w)
{
    auto *box = new QWidget;
    auto *l = new QHBoxLayout(box);
    l->setContentsMargins(4, 0, 4, 0);
    l->addWidget(w);
    return box;
}

ServerTable::ServerTable(Servers *s, QWidget *parent) : QTreeWidget(parent), m_servers(s)
{
    setColumnCount(6);
    setHeaderLabels({"Name", "What it is", "Address", "State", "At login", ""});
    setRootIsDecorated(false);
    setIndentation(0);
    setIconSize({22, 22});
    setUniformRowHeights(false);
    setAllColumnsShowFocus(true);
    setSelectionMode(SingleSelection);
    setVerticalScrollMode(ScrollPerPixel);
    setContextMenuPolicy(Qt::CustomContextMenu);
    setAccessibleName("Servers");
    header()->setSectionsMovable(false);
    header()->setStretchLastSection(false);
    header()->setMinimumSectionSize(60);
    header()->setSectionResizeMode(NameCol, QHeaderView::Stretch);
    const int widths[] = {0, 108, 165, 215, 76, 112};
    for (int c = 1; c < 6; c++)
        header()->resizeSection(c, widths[c]);
    header()->setSectionResizeMode(LoginCol, QHeaderView::Fixed);
    header()->setSectionResizeMode(ActionCol, QHeaderView::Fixed);
    connect(s, &Servers::changed, this, &ServerTable::fill);
    connect(this, &QTreeWidget::itemSelectionChanged, this, [this] {
        if (!m_filling)
            emit chosen();
    });
    connect(this, &QWidget::customContextMenuRequested, this, &ServerTable::menu);
    connect(this, &QTreeWidget::itemDoubleClicked, this, [this](QTreeWidgetItem *r, int) {
        m_servers->open(r->data(0, Qt::UserRole).toString());
    });
    connect(this, &QTreeWidget::itemClicked, this, [this](QTreeWidgetItem *r, int) {
        if (r == m_quiet) {
            m_open = !m_open;
            r->setExpanded(m_open);
            r->setText(NameCol, (m_open ? "▾  " : "▸  ") + r->data(0, Qt::UserRole + 1).toString());
        }
    });
}

QString ServerTable::current() const
{
    const auto sel = selectedItems();
    return sel.isEmpty() ? QString() : sel.first()->data(0, Qt::UserRole).toString();
}

void ServerTable::choose(const QString &key)
{
    m_wanted = key;
    if (auto *r = m_rows.value(key)) {
        setCurrentItem(r);
        m_wanted.clear();
    }
}

void ServerTable::fill()
{
    QStringList shape;
    for (const Item &i : m_servers->items())
        shape << QString::number(i.group) + i.key;
    const QString had = current();
    m_filling = true;
    if (shape != m_shape || m_rows.isEmpty()) {
        m_shape = shape;
        build();
    }
    for (const Item &i : m_servers->items())
        write(m_rows[i.key], i);
    QString want = !m_wanted.isEmpty() && m_rows.contains(m_wanted) ? std::exchange(m_wanted, QString()) : had;
    if (!m_rows.contains(want) && !m_servers->items().isEmpty())
        want = m_servers->items().first().key;
    if (auto *r = m_rows.value(want); r && !r->isSelected())
        setCurrentItem(r);
    m_filling = false;
    emit chosen();
}

void ServerTable::build()
{
    const int scroll = verticalScrollBar() ? verticalScrollBar()->value() : 0;
    clear();
    m_rows.clear();
    m_quiet = nullptr;
    QTreeWidgetItem *group = nullptr;
    int last = -1;
    int quiet = 0;
    bool helpers = false;
    for (const Item &i : m_servers->items()) {
        quiet += i.group == Item::Quiet;
        helpers = helpers || (i.group == Item::Quiet && i.container);
    }
    auto heading = [&](const QString &text) {
        group = new QTreeWidgetItem(this);
        group->setText(NameCol, text);
        group->setFlags(Qt::ItemIsEnabled);
        group->setSizeHint(0, {0, Row});
        return group;
    };
    auto title = [&](const QString &text) {
        heading(text);
        QFont f = font();
        f.setBold(true);
        group->setFont(NameCol, f);
        group->setForeground(NameCol, bits::accentText(palette()));
        group->setExpanded(true);
    };
    title("My servers");
    if (m_servers->items().isEmpty() || m_servers->items().first().group != Item::Mine) {
        auto *none = new QTreeWidgetItem(group);
        none->setText(NameCol, "None yet. Add one, or take over one that is already running.");
        none->setFlags(Qt::NoItemFlags);
        none->setSizeHint(0, {0, Row});
        none->setFirstColumnSpanned(true);
    }
    last = Item::Mine;
    for (const Item &i : m_servers->items()) {
        if (i.group != last) {
            last = i.group;
            if (i.group == Item::Found) {
                title("Found on this computer");
                auto *all = new QPushButton("Take over several");
                all->setToolTip("Shows each one with its safety check, and you choose");
                connect(all, &QPushButton::clicked, this, [this] { m_servers->chooseTakeOver(); });
                auto *box = new QWidget;
                auto *l = new QHBoxLayout(box);
                l->setContentsMargins(4, 0, 4, 0);
                l->addStretch();
                l->addWidget(all);
                group->setFirstColumnSpanned(true);
                setItemWidget(group, NameCol, box);
                // The widget covers the row's own text, so it brings the title along.
                auto *t = new QLabel(group->text(NameCol));
                t->setStyleSheet("font-weight: bold; color: " + bits::accentText(palette()).name());
                l->insertWidget(0, t);
                group->setText(NameCol, {});
            } else {
                m_quiet = heading(QString());
                m_quiet->setData(0, Qt::UserRole + 1, QString(helpers ? "System programs, Claude and containers without a port (%1)" : "System programs and Claude (%1)").arg(quiet));
                m_quiet->setText(NameCol, (m_open ? "▾  " : "▸  ") + m_quiet->data(0, Qt::UserRole + 1).toString());
                m_quiet->setForeground(NameCol, bits::faint(palette()));
                m_quiet->setFirstColumnSpanned(true);
                m_quiet->setExpanded(m_open);
            }
        }
        auto *r = new QTreeWidgetItem(group);
        const QString key = i.key;
        r->setData(0, Qt::UserRole, key);
        r->setSizeHint(0, {0, Row});
        for (int c : {WhatCol, AddressCol})
            r->setForeground(c, bits::faint(palette()));
        m_rows[key] = r;
        if (i.group == Item::Mine) {
            auto *sw = new Switch;
            connect(sw, &QAbstractButton::clicked, this, [this, key] {
                if (const Item *i = m_servers->find(key))
                    m_servers->setLogin(key, !i->login);
            });
            setItemWidget(r, LoginCol, middle(sw));
        }
        auto *b = new QPushButton;
        connect(b, &QPushButton::clicked, this, [this, key] {
            choose(key);
            m_servers->act(key);
        });
        setItemWidget(r, ActionCol, middle(b));
    }
    verticalScrollBar()->setValue(scroll);
}

void ServerTable::write(QTreeWidgetItem *r, const Item &i)
{
    r->setText(NameCol, i.name);
    r->setIcon(NameCol, i.icon);
    r->setToolTip(NameCol, i.folder.toHtmlEscaped());
    r->setText(WhatCol, i.what);
    r->setText(AddressCol, i.address());
    r->setForeground(AddressCol, i.up() && !i.url.isEmpty() ? bits::accentText(palette()) : bits::faint(palette()));
    const QString busy = m_servers->busy(i.key);
    r->setText(StateCol, busy.isEmpty() ? i.stateText() : busy + "…");
    r->setToolTip(StateCol, (i.group == Item::Mine ? i.note : i.whyNot).toHtmlEscaped());
    using namespace bits;
    const Tone t = !busy.isEmpty() || i.state == Item::Starting || i.state == Item::Stopping ? Wait
        : i.state == Item::Crashed                                                          ? Bad
        : i.up()                                                                            ? Good
                                                                                            : Idle;
    r->setIcon(StateCol, dot(tone(t, palette()), 4, 22));
    r->setForeground(StateCol, t == Bad ? QBrush(tone(Bad, palette())) : i.up() ? palette().brush(QPalette::Text) : QBrush(faint(palette())));
    if (auto *w = itemWidget(r, LoginCol))
        if (auto *sw = w->findChild<QAbstractButton *>()) {
            sw->setChecked(i.login);
            sw->setAccessibleName("Start " + i.name + " at login");
            sw->setToolTip(i.login ? "Starts when you log in" : "Does not start when you log in");
            sw->setEnabled(busy.isEmpty());
        }
    if (auto *w = itemWidget(r, ActionCol))
        if (auto *b = w->findChild<QPushButton *>()) {
            const QString a = i.action();
            b->setText(a);
            b->setVisible(!a.isEmpty());
            b->setEnabled(busy.isEmpty() && i.state != Item::Stopping);
            b->setAccessibleName(a + " " + i.name);
        }
}

void ServerTable::menu(const QPoint &at)
{
    auto *r = itemAt(at);
    const Item *i = r ? m_servers->find(r->data(0, Qt::UserRole).toString()) : nullptr;
    if (!i)
        return;
    choose(i->key);
    const QString key = i->key;
    QMenu m(this);
    if (const QString a = i->action(); !a.isEmpty())
        m.addAction(a, this, [=, this] { m_servers->act(key); });
    if (i->group == Item::Mine && i->up() && i->state != Item::Elsewhere)
        m.addAction("Restart", this, [=, this] { m_servers->restart(key); });
    if (!i->url.isEmpty())
        m.addAction("Open in browser", this, [=, this] { m_servers->open(key); });
    if (i->group == Item::Mine) {
        m.addAction("Edit", this, [=, this] { m_servers->edit(key); });
        m.addSeparator();
        m.addAction("Remove", this, [=, this] { m_servers->remove(key); })->setEnabled(i->removable());
    }
    if (!m.isEmpty())
        m.exec(viewport()->mapToGlobal(at));
}
