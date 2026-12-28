#include "panel.h"
#include "bits.h"
#include "engine.h"
#include "platform.h"
#include "servers.h"
#include <QApplication>
#include <QFontDatabase>
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QLabel>
#include <QMouseEvent>
#include <QPainter>
#include <QPushButton>
#include <QScreen>
#include <QScrollArea>
#include <QScrollBar>

// One server: click it to see the end of its log.
class Card : public QWidget
{
public:
    std::function<void()> clicked;
    bool open = false;
    explicit Card(QWidget *parent = nullptr) : QWidget(parent)
    {
        setCursor(Qt::PointingHandCursor);
        setFocusPolicy(Qt::StrongFocus);
    }

protected:
    void paintEvent(QPaintEvent *) override
    {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing);
        QColor fill = palette().color(QPalette::WindowText), edge = fill;
        fill.setAlphaF(.045f);
        edge.setAlphaF(.14f);
        p.setBrush(fill);
        p.setPen(open || hasFocus() ? bits::accent(palette()) : edge);
        p.drawRoundedRect(QRectF(rect()).adjusted(.5, .5, -.5, -.5), 8, 8);
    }
    void mouseReleaseEvent(QMouseEvent *e) override
    {
        if (e->button() == Qt::LeftButton && rect().contains(e->pos()))
            clicked();
    }
    void keyPressEvent(QKeyEvent *e) override
    {
        if (e->key() == Qt::Key_Return || e->key() == Qt::Key_Space)
            clicked();
        else
            QWidget::keyPressEvent(e);
    }
};

static QPushButton *link(const QString &text)
{
    auto *b = new QPushButton(text);
    b->setStyleSheet(QString("QPushButton { border: none; background: none; color: %1; padding: 2px 0; min-width: 0; }"
                             "QPushButton:hover, QPushButton:focus { text-decoration: underline; } QPushButton:disabled { color: palette(mid); }")
                         .arg(bits::accentText(qApp->palette()).name()));
    b->setCursor(Qt::PointingHandCursor);
    return b;
}

static QLabel *label(const QString &name, bool faint)
{
    auto *l = new QLabel;
    l->setObjectName(name);
    l->setTextFormat(Qt::PlainText);
    if (faint) {
        QPalette p = l->palette();
        p.setColor(QPalette::WindowText, bits::faint(p));
        l->setPalette(p);
    }
    return l;
}

Panel::Panel(Servers *s) : QWidget(nullptr, Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint), m_servers(s)
{
    setAttribute(Qt::WA_TranslucentBackground);
    setWindowTitle("TrayTya");
    setFixedWidth(392);
    auto *all = new QVBoxLayout(this);
    all->setContentsMargins(12, 12, 12, 12);
    all->setSpacing(8);
    auto *head = new QHBoxLayout;
    auto *title = new QLabel("TrayTya");
    QFont f = title->font();
    f.setBold(true);
    f.setPointSizeF(f.pointSizeF() * 1.1);
    title->setFont(f);
    m_count = label("count", true);
    auto *open = new QPushButton("Open window");
    connect(open, &QPushButton::clicked, this, [this] {
        hide();
        emit windowAsked({});
    });
    head->addWidget(title);
    head->addWidget(m_count, 1);
    head->addWidget(open);
    all->addLayout(head);

    auto *area = new QScrollArea;
    area->setWidgetResizable(true);
    area->setFrameShape(QFrame::NoFrame);
    area->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    area->viewport()->setAutoFillBackground(false);
    auto *inside = new QWidget;
    inside->setObjectName("inside");
    inside->setAutoFillBackground(false);
    m_cards = new QVBoxLayout(inside);
    m_cards->setContentsMargins(0, 0, 0, 0);
    m_cards->setSpacing(8);
    area->setWidget(inside);
    inside->setAutoFillBackground(false);
    all->addWidget(area, 1);

    m_foot = new QWidget;
    auto *foot = new QHBoxLayout(m_foot);
    foot->setContentsMargins(4, 0, 0, 0);
    m_more = label("more", true);
    auto *show = link("Show");
    connect(show, &QPushButton::clicked, this, [this] {
        hide();
        emit windowAsked({});
    });
    foot->addWidget(m_more, 1);
    foot->addWidget(show);
    all->addWidget(m_foot);
    connect(s, &Servers::changed, this, [this] {
        if (isVisible())
            fill();
    });
}

void Panel::toggle()
{
    // The click on the tray icon has already closed it by taking the focus away.
    if (isVisible() || (m_hidden.isValid() && m_hidden.elapsed() < 250)) {
        hide();
        return;
    }
    fill();
    platform::placePanel(this, QCursor::pos());
    show();
    raise();
    activateWindow();
    m_servers->refresh();
}

bool Panel::event(QEvent *e)
{
    // A question about stopping something belongs to the panel, so it stays for that.
    if (e->type() == QEvent::WindowDeactivate && !QApplication::activeModalWidget())
        hide();
    if (e->type() == QEvent::Hide)
        m_hidden.start();
    return QWidget::event(e);
}

void Panel::keyPressEvent(QKeyEvent *e)
{
    e->key() == Qt::Key_Escape ? hide() : QWidget::keyPressEvent(e);
}

void Panel::paintEvent(QPaintEvent *)
{
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing);
    const QColor w = palette().color(QPalette::Window);
    QLinearGradient g(0, 0, 0, qMin(height(), 420));
    g.setColorAt(0, w.lightness() < 128 ? w.lighter(260) : w.lighter(104));
    g.setColorAt(.14, w.lightness() < 128 ? w.lighter(170) : w);
    g.setColorAt(1, w.lightness() < 128 ? w.lighter(120) : w);
    QColor edge = palette().color(QPalette::WindowText);
    edge.setAlphaF(.25f);
    p.setBrush(g);
    p.setPen(edge);
    p.drawRoundedRect(QRectF(rect()).adjusted(.5, .5, -.5, -.5), 10, 10);
}

void Panel::fill()
{
    QStringList shape{m_open};
    int more = 0;
    for (const Item &i : m_servers->items()) {
        if (i.group == Item::Mine)
            shape << i.key;
        else if (i.group == Item::Found && i.canAdopt && i.state == Item::Running)
            more++;
    }
    const int on = m_servers->running();
    m_count->setText(on ? QString("%1 running").arg(on) : "Nothing running");
    m_more->setText(more == 1 ? QString("1 more server found on this computer") : QString("%1 more servers found on this computer").arg(more));
    m_foot->setVisible(more > 0);

    if (shape != m_shape) {
        m_shape = shape;
        m_rows.clear();
        m_lines = nullptr;
        while (QLayoutItem *l = m_cards->takeAt(0)) {
            if (l->widget()) {
                l->widget()->hide();
                l->widget()->deleteLater();
            }
            delete l;
        }
        for (const Item &i : m_servers->items()) {
            if (i.group != Item::Mine)
                continue;
            const QString key = i.key;
            auto *c = new Card;
            c->open = key == m_open;
            c->clicked = [this, key] {
                m_open = m_open == key ? QString() : key;
                fill();
            };
            auto *box = new QVBoxLayout(c);
            box->setContentsMargins(12, 10, 12, 10);
            box->setSpacing(8);
            auto *top = new QHBoxLayout;
            top->setSpacing(12);
            auto *pic = new QLabel;
            pic->setPixmap(i.icon.pixmap(QSize(36, 36), devicePixelRatioF()));
            auto *words = new QVBoxLayout;
            words->setSpacing(2);
            auto *name = label("name", false);
            QFont f = name->font();
            f.setBold(true);
            name->setFont(f);
            name->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
            auto *line = new QHBoxLayout;
            line->setSpacing(6);
            line->addWidget(label("dot", false));
            auto *state = label("state", true);
            state->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
            line->addWidget(state, 1);
            words->addWidget(name);
            words->addLayout(line);
            auto *sw = new Switch;
            connect(sw, &QAbstractButton::clicked, this, [this, key] { m_servers->act(key); });
            top->addWidget(pic);
            top->addLayout(words, 1);
            top->addWidget(sw);
            box->addLayout(top);
            if (c->open) {
                m_lines = label("lines", false);
                m_lines->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
                m_lines->setAutoFillBackground(true);
                m_lines->setBackgroundRole(QPalette::Base);
                m_lines->setMargin(8);
                m_lines->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Fixed);
                m_lines->setFixedHeight(4 * m_lines->fontMetrics().lineSpacing() + 18);
                box->addWidget(m_lines);
                auto *links = new QHBoxLayout;
                auto *open = link("Open");
                auto *again = link("Restart");
                auto *full = link("Full log");
                open->setObjectName("open");
                again->setObjectName("again");
                connect(open, &QPushButton::clicked, this, [this, key] {
                    m_servers->open(key);
                    hide();
                });
                connect(again, &QPushButton::clicked, this, [this, key] { m_servers->restart(key); });
                connect(full, &QPushButton::clicked, this, [this, key] {
                    hide();
                    emit windowAsked(key);
                });
                for (auto *b : {open, again, full})
                    links->addWidget(b);
                links->setSpacing(18);
                links->addStretch();
                box->addLayout(links);
            }
            m_cards->addWidget(c);
            m_rows[key] = c;
        }
        if (m_rows.isEmpty()) {
            auto *none = label("none", true);
            none->setText("No servers yet. Open the window to add one.");
            m_cards->addWidget(none);
        }
        m_cards->addStretch();
    }
    for (const Item &i : m_servers->items()) {
        QWidget *c = m_rows.value(i.key);
        if (i.group != Item::Mine || !c)
            continue;
        const QString busy = m_servers->busy(i.key);
        c->findChild<QLabel *>("name")->setText(i.name);
        const QString where = i.state == Item::Running && !i.address().isEmpty() ? ", " + i.address() : QString();
        c->findChild<QLabel *>("state")->setText(busy.isEmpty() ? i.stateText() + where : busy + "…");
        using namespace bits;
        const Tone t = !busy.isEmpty() || i.state == Item::Starting ? Wait : i.state == Item::Crashed ? Bad : i.up() ? Good : Idle;
        c->findChild<QLabel *>("dot")->setPixmap(dot(tone(t, palette()), devicePixelRatioF()));
        auto *sw = c->findChild<QAbstractButton *>(QString(), Qt::FindDirectChildrenOnly);
        if (auto *s = dynamic_cast<Switch *>(sw)) {
            s->setChecked(i.up());
            s->setEnabled(busy.isEmpty() && !i.action().isEmpty());
            s->setAccessibleName(i.action() + " " + i.name);
            s->setToolTip(i.action());
        }
        if (i.key == m_open) {
            c->findChild<QPushButton *>("open")->setEnabled(i.up() && i.url.startsWith("http"));
            c->findChild<QPushButton *>("again")->setEnabled(busy.isEmpty() && i.state == Item::Running);
        }
    }
    if (m_lines)
        readLog();
    m_cards->activate();
    auto *inside = m_cards->parentWidget();
    const int need = inside->sizeHint().height();
    const auto m = layout()->contentsMargins();
    int rest = m.top() + m.bottom() + layout()->spacing() + layout()->itemAt(0)->sizeHint().height();
    if (more > 0)
        rest += layout()->spacing() + m_foot->sizeHint().height();
    const int room = int(screen()->availableGeometry().height() * .75);
    m_cards->setContentsMargins(0, 0, need + rest > room ? 14 : 0, 0);
    setFixedHeight(qMin(need + rest, room));
}

void Panel::readLog()
{
    if (m_reading)
        return;
    m_reading = true;
    const QString key = m_open;
    engine::run(this, {"logs", key, "-n", "4"}, [this, key](bool ok, const QByteArray &out, const QString &error) {
        m_reading = false;
        if (key != m_open || !m_lines)
            return;
        const QString text = ok ? QString::fromUtf8(out).trimmed() : error;
        m_lines->setText(text.isEmpty() ? "Nothing in the log yet." : text);
    });
}
