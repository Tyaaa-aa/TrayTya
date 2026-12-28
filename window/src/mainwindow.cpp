#include "mainwindow.h"
#include "bits.h"
#include "logpane.h"
#include "servers.h"
#include "table.h"
#include <QCloseEvent>
#include <QHBoxLayout>
#include <QLabel>
#include <QMenu>
#include <QPushButton>
#include <QSettings>
#include <QShortcut>
#include <QSplitter>
#include <QToolButton>
#include <QWindow>

MainWindow::MainWindow(Servers *s, QMenu *more) : m_servers(s)
{
    setWindowTitle("TrayTya");
    auto button = [this](const QString &text, auto what) {
        auto *b = new QPushButton(text);
        connect(b, &QPushButton::clicked, this, what);
        return b;
    };
    auto *add = button("Add server", [this] { m_servers->edit({}); });
    bits::prominent(add);
    m_scan = button("Scan", [this] { m_servers->scan(); });
    m_scan->setToolTip("Looks again for servers and programs on this computer");
    m_open = button("Open in browser", [this] { m_servers->open(m_table->current()); });
    m_restart = button("Restart", [this] { m_servers->restart(m_table->current()); });
    m_edit = button("Edit", [this] { m_servers->edit(m_table->current()); });
    auto *dots = new QToolButton;
    dots->setText("⋯");
    dots->setToolTip("More");
    dots->setAccessibleName("More");
    dots->setMenu(more);
    dots->setPopupMode(QToolButton::InstantPopup);
    dots->setStyleSheet("QToolButton::menu-indicator { image: none; }");

    auto *bar = new QHBoxLayout;
    bar->addWidget(add);
    bar->addWidget(m_scan);
    bar->addStretch();
    for (QWidget *w : std::initializer_list<QWidget *>{m_open, m_restart, m_edit, dots})
        bar->addWidget(w);

    m_problem = new QLabel;
    m_problem->setTextFormat(Qt::PlainText);
    m_problem->setWordWrap(true);
    m_problem->hide();
    m_table = new ServerTable(s);
    m_log = new LogPane;
    m_split = new QSplitter;
    m_split->setChildrenCollapsible(false);
    m_split->addWidget(m_table);
    m_split->addWidget(m_log);
    m_split->setHandleWidth(10);
    m_table->setMinimumSize(420, 160);
    m_log->setMinimumSize(260, 120);

    auto *all = new QVBoxLayout(this);
    all->setContentsMargins(12, 12, 12, 12);
    all->setSpacing(10);
    all->addLayout(bar);
    all->addWidget(m_problem);
    all->addWidget(m_split, 1);

    connect(s, &Servers::changed, this, &MainWindow::update);
    connect(s, &Servers::select, m_table, &ServerTable::choose);
    connect(m_table, &ServerTable::chosen, this, &MainWindow::update);
    connect(m_log, &LogPane::moveAsked, this, [this] { place(!m_side); });
    connect(new QShortcut(QKeySequence::Refresh, this), &QShortcut::activated, this, [this] { m_servers->scan(); });

    QSettings set;
    if (!restoreGeometry(set.value("window").toByteArray()))
        resize(1000, 780);
    m_side = set.value("logAtSide").toBool();
    place(m_side);
    update();
}

void MainWindow::place(bool side)
{
    QSettings set;
    if (isVisible())
        set.setValue(m_side ? "splitSide" : "splitBelow", m_split->sizes().first());
    m_side = side;
    set.setValue("logAtSide", side);
    m_split->setOrientation(side ? Qt::Horizontal : Qt::Vertical);
    m_log->setAtSide(side);
    const int whole = side ? width() : height();
    const int first = set.value(side ? "splitSide" : "splitBelow", whole * (side ? 66 : 62) / 100).toInt();
    m_split->setSizes({first, qMax(200, whole - first)});
    m_split->setStretchFactor(0, side ? 2 : 1);
    m_split->setStretchFactor(1, 1);
}

void MainWindow::update()
{
    const Item *i = m_servers->find(m_table->current());
    const bool mine = i && i->group == Item::Mine;
    const bool free = i && m_servers->busy(i->key).isEmpty();
    m_open->setEnabled(i && i->up() && i->url.startsWith("http"));
    m_restart->setEnabled(mine && free && (i->state == Item::Running || i->state == Item::Starting));
    m_edit->setEnabled(mine);
    m_scan->setEnabled(!m_servers->scanning());
    m_scan->setText(m_servers->scanning() ? "Scanning…" : "Scan");
    m_problem->setText(m_servers->problem());
    m_problem->setVisible(!m_servers->problem().isEmpty());
    // A hidden window has nobody reading its log.
    if (isVisible())
        m_log->show(i);
}

void MainWindow::raiseIt(const QString &key)
{
    if (!key.isEmpty())
        m_table->choose(key);
    show();
    if (isMinimized())
        showNormal();
    raise();
    activateWindow();
    update();
    m_servers->scan();
}

void MainWindow::closeEvent(QCloseEvent *e)
{
    QSettings set;
    set.setValue("window", saveGeometry());
    set.setValue(m_side ? "splitSide" : "splitBelow", m_split->sizes().first());
    m_log->show(nullptr);
    e->accept();
    emit closed();
}
