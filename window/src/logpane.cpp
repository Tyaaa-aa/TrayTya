#include "logpane.h"
#include "bits.h"
#include "engine.h"
#include <QApplication>
#include <QClipboard>
#include <QFontDatabase>
#include <QJsonDocument>
#include <QLabel>
#include <QLineEdit>
#include <QPainter>
#include <QPlainTextEdit>
#include <QProcess>
#include <QPushButton>
#include <QRegularExpression>
#include <QScrollBar>
#include <QTextDocumentFragment>
#include <QToolButton>
#include <QVBoxLayout>

static QIcon moveIcon(bool toSide, const QPalette &pal)
{
    QPixmap px(32, 32);
    px.setDevicePixelRatio(2);
    px.fill(Qt::transparent);
    QPainter p(&px);
    p.setRenderHint(QPainter::Antialiasing);
    p.setPen(QPen(pal.color(QPalette::ButtonText), 1.3));
    p.drawRect(QRectF(1, 1.5, 14, 13));
    toSide ? p.drawLine(QPointF(10, 1.5), QPointF(10, 14.5)) : p.drawLine(QPointF(1, 10), QPointF(15, 10));
    p.end();
    return px;
}

LogPane::LogPane(QWidget *parent) : QWidget(parent)
{
    auto *title = new QLabel("Log");
    QFont bold = title->font();
    bold.setBold(true);
    title->setFont(bold);
    m_name = new QLabel;
    m_name->setTextFormat(Qt::PlainText);
    m_name->setEnabled(false);
    m_name->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
    m_search = new QLineEdit;
    m_search->setPlaceholderText("Search the log");
    m_search->setClearButtonEnabled(true);
    m_search->setAccessibleName("Search the log");
    auto *copy = new QPushButton("Copy");
    copy->setToolTip("Copies what you selected, or the whole log");
    m_move = new QToolButton;
    m_text = new QPlainTextEdit;
    m_text->setReadOnly(true);
    m_text->setUndoRedoEnabled(false);
    m_text->setMaximumBlockCount(10000);
    m_text->setLineWrapMode(QPlainTextEdit::NoWrap);
    m_text->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    m_text->setAccessibleName("Log");
    m_bar = new QHBoxLayout;
    m_bar->addWidget(title);
    m_bar->addWidget(m_name, 1);
    m_bar->addWidget(copy);
    m_bar->addWidget(m_move);
    m_all = new QVBoxLayout(this);
    m_all->setContentsMargins(0, 0, 0, 0);
    m_all->addLayout(m_bar);
    m_all->addWidget(m_text, 1);
    setAtSide(false);
    connect(m_move, &QToolButton::clicked, this, &LogPane::moveAsked);
    connect(m_search, &QLineEdit::textChanged, this, [this] { find(false); });
    connect(m_search, &QLineEdit::returnPressed, this, [this] { find(true); });
    connect(copy, &QPushButton::clicked, this, [this] {
        if (m_hint)
            return;
        const auto c = m_text->textCursor();
        QApplication::clipboard()->setText(c.hasSelection() ? c.selection().toPlainText() : m_text->toPlainText());
    });
}

LogPane::~LogPane() { stop(); }

void LogPane::setAtSide(bool side)
{
    m_bar->removeWidget(m_search);
    m_all->removeWidget(m_search);
    if (side)
        m_all->insertWidget(1, m_search);
    else
        m_bar->insertWidget(2, m_search);
    m_search->setMaximumWidth(side ? QWIDGETSIZE_MAX : 220);
    m_move->setIcon(moveIcon(!side, palette()));
    m_move->setToolTip(side ? "Move the log below" : "Move the log to the side");
    m_move->setAccessibleName(m_move->toolTip());
}

void LogPane::stop()
{
    if (!m_follow)
        return;
    m_follow->disconnect(this);
    connect(m_follow, &QProcess::finished, m_follow, &QObject::deleteLater);
    m_follow->setParent(qApp);
    // It only reads: this never touches the server itself.
    m_follow->kill();
    m_follow = nullptr;
}

void LogPane::hint(const QString &text)
{
    m_text->clear();
    m_hint = true;
    QTextCharFormat f;
    f.setForeground(bits::faint(palette()));
    m_text->textCursor().insertText(text, f);
}

void LogPane::show(const Item *i)
{
    const QString key = i ? QString::number(i->group) + i->key : QString();
    if (key == m_key && !key.isEmpty())
        return;
    stop();
    m_key = key;
    m_rest.clear();
    m_name->setText(i ? i->name : QString());
    if (!i)
        return hint("Choose a server above to see its log.");
    if (i->group != Item::Mine)
        return hint(i->state == Item::Stopped ? "It is not running. Add it, and its log shows up here."
                : i->canAdopt                 ? "Its log shows up here once TrayTya has taken it over."
                                              : i->what + ", started by something else, so there is no log to show here. " + i->whyNot);
    m_empty = i->adopted ? "It was started elsewhere, so it still writes its log there. After a restart from here, its log shows up here."
                         : "Nothing in the log yet.";
    hint(m_empty);
    m_follow = new QProcess(this);
    connect(m_follow, &QProcess::readyReadStandardOutput, this, &LogPane::read);
    m_follow->start(engine::program(), {"logs", i->key, "-n", "2000", "-f", "--json"}, QIODevice::ReadOnly);
}

void LogPane::read()
{
    static const QRegularExpression bad("\\b(\\w*error|\\w*exception|traceback|fatal|panicked|failed)\\b|exit code [1-9]", QRegularExpression::CaseInsensitiveOption);
    m_rest += m_follow->readAllStandardOutput();
    const auto end = m_rest.lastIndexOf('\n');
    if (end < 0)
        return;
    const QByteArray part = m_rest.left(end);
    m_rest.remove(0, end + 1);
    if (std::exchange(m_hint, false))
        m_text->clear();
    auto *bar = m_text->verticalScrollBar();
    const bool atEnd = bar->value() >= bar->maximum() - 2;
    QTextCharFormat time, text, wrong;
    time.setForeground(bits::faint(palette()));
    text.setForeground(palette().color(QPalette::Text));
    wrong.setForeground(bits::tone(bits::Bad, palette()));
    QTextCursor c(m_text->document());
    c.beginEditBlock();
    c.movePosition(QTextCursor::End);
    for (const QByteArray &l : part.split('\n')) {
        const QJsonObject o = QJsonDocument::fromJson(l).object();
        if (o.isEmpty())
            continue;
        if (!m_text->document()->isEmpty())
            c.insertBlock();
        const qint64 at = qint64(o["at"].toDouble() / 1000);
        c.insertText(at ? QDateTime::fromMSecsSinceEpoch(at).toString("HH:mm:ss  ") : QString("          "), time);
        const QString s = o["text"].toString();
        c.insertText(s, bad.match(s).hasMatch() ? wrong : text);
    }
    c.endEditBlock();
    if (atEnd)
        bar->setValue(bar->maximum());
}

void LogPane::find(bool next)
{
    const QString what = m_search->text();
    QList<QTextEdit::ExtraSelection> all;
    QTextEdit::ExtraSelection s;
    s.format.setBackground(bits::accent(palette()));
    s.format.setForeground(palette().color(QPalette::Base));
    if (!what.isEmpty() && !m_hint)
        for (QTextCursor c = m_text->document()->find(what); !c.isNull() && all.size() < 2000; c = m_text->document()->find(what, c)) {
            s.cursor = c;
            all << s;
        }
    m_text->setExtraSelections(all);
    if (all.isEmpty())
        return;
    // The newest is what one usually looks for; Enter goes back from there.
    QTextCursor to = all.last().cursor;
    if (next)
        for (const auto &e : all)
            if (e.cursor.position() < m_text->textCursor().position())
                to = e.cursor;
    to.setPosition(to.position());
    m_text->setTextCursor(to);
    m_text->centerCursor();
}
