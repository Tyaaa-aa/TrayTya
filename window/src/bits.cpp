#include "bits.h"
#include <QFileInfo>
#include <QPainter>
#include <QPushButton>
#include <QSvgRenderer>

static bool dark(const QPalette &p) { return p.color(QPalette::Window).lightness() < 128; }

// Qt only knows the older spelling of links inside an SVG, and leaves out what the newer one colours.
static QIcon svg(const QString &file)
{
    QFile f(file);
    if (!f.open(QIODevice::ReadOnly) || f.size() > 1 << 20)
        return QIcon(file);
    QByteArray text = f.readAll();
    if (text.contains("xlink:") || !text.contains(" href=\"#"))
        return QIcon(file);
    text.replace(" href=\"#", " xlink:href=\"#").replace("<svg ", "<svg xmlns:xlink=\"http://www.w3.org/1999/xlink\" ");
    QSvgRenderer r(text);
    r.setAspectRatioMode(Qt::KeepAspectRatio);
    QIcon out;
    for (int s : {22, 36, 44, 72, 144}) {
        QPixmap px(s, s);
        px.fill(Qt::transparent);
        QPainter p(&px);
        r.render(&p, QRectF(0, 0, s, s));
        p.end();
        out.addPixmap(px);
    }
    return r.isValid() ? out : QIcon(file);
}

QIcon bits::icon(const QString &from, const QString &name)
{
    if (QFileInfo(from).isAbsolute()) {
        const QIcon i = from.endsWith(".svg", Qt::CaseInsensitive) ? svg(from) : QIcon(from);
        if (!i.pixmap(32, 32).isNull())
            return i;
    } else if (!from.isEmpty() && QIcon::hasThemeIcon(from)) {
        return QIcon::fromTheme(from);
    }
    QString letter = "?";
    for (const QChar c : name)
        if (c.isLetterOrNumber()) {
            letter = c.toUpper();
            break;
        }
    uint sum = 0;
    for (const QChar c : name)
        sum = sum * 31 + c.unicode();
    QIcon out;
    for (int s : {22, 36, 44, 72}) {
        QPixmap px(s, s);
        px.fill(Qt::transparent);
        QPainter p(&px);
        p.setRenderHint(QPainter::Antialiasing);
        const QRectF r(.5, .5, s - 1, s - 1);
        p.setBrush(QColor::fromHsl(int(sum % 360), 105, 82));
        p.setPen(QColor(255, 255, 255, 89));
        p.drawRoundedRect(r, s * .22, s * .22);
        QFont f;
        f.setBold(true);
        f.setPixelSize(int(s * .56));
        p.setFont(f);
        p.setPen(Qt::white);
        p.drawText(r, Qt::AlignCenter, letter);
        out.addPixmap(px);
    }
    return out;
}

QColor bits::accent(const QPalette &p)
{
    // Some themes keep their selection grey and show their real colour only in links.
    for (const auto role : {
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
             QPalette::Accent,
#endif
             QPalette::Highlight, QPalette::Link})
        if (const QColor c = p.color(role); c.hslSaturation() > 60 && qAbs(c.lightness() - p.color(QPalette::Window).lightness()) > 50)
            return c;
    return dark(p) ? "#FF9A52" : "#C4530A";
}

QColor bits::accentText(const QPalette &p)
{
    // Strong enough to read as words, on a light and on a dark window.
    const QColor c = accent(p);
    return QColor::fromHsl(c.hslHue(), c.hslSaturation(), dark(p) ? qMax(168, c.lightness()) : qMin(88, c.lightness()));
}

QColor bits::faint(const QPalette &p)
{
    QColor c = p.color(QPalette::WindowText);
    c.setAlphaF(.68f);
    return c;
}

QColor bits::tone(Tone t, const QPalette &p)
{
    const bool d = dark(p);
    switch (t) {
    case Good: return d ? "#5FB36F" : "#2C7A3C";
    case Bad: return d ? "#F0716A" : "#B3261E";
    case Wait: return d ? "#E0A040" : "#8A5A00";
    case Idle: return d ? "#6A7074" : "#8A9094";
    }
    return {};
}

QPixmap bits::dot(const QColor &c, qreal ratio, int box)
{
    QPixmap px(QSize(box, box) * ratio);
    px.setDevicePixelRatio(ratio);
    px.fill(Qt::transparent);
    QPainter p(&px);
    p.setRenderHint(QPainter::Antialiasing);
    p.setPen(Qt::NoPen);
    p.setBrush(c);
    p.drawEllipse(QPointF(box / 2., box / 2.), 4, 4);
    return px;
}

QIcon bits::tray(bool on, const QPalette &p)
{
    return QIcon(QString(":/tray/%1-%2.svg").arg(dark(p) ? "dark" : "light", on ? "on" : "off"));
}

void bits::prominent(QPushButton *b)
{
    const QColor a = accent(b->palette());
    // Dark enough for white text to be readable on any accent colour.
    const auto shade = [&](int l) { return QColor::fromHsl(a.hslHue(), qMin(235, a.hslSaturation()), l).name(); };
    b->setMinimumHeight(b->sizeHint().height());
    b->setStyleSheet(QString("QPushButton { color: white; font-weight: bold; padding: 0 14px; border-radius: 4px; border: 1px solid %1;"
                             " background: qlineargradient(x1:0, y1:0, x2:0, y2:1, stop:0 %2, stop:.5 %3, stop:.51 %4, stop:1 %3); }"
                             "QPushButton:hover { background: %3; } QPushButton:pressed { background: %4; } QPushButton:focus { border-color: white; }")
                         .arg(shade(150), shade(112), shade(94), shade(80)));
}

Switch::Switch(QWidget *parent) : QAbstractButton(parent)
{
    setCheckable(true);
    setFixedSize(sizeHint());
    setCursor(Qt::PointingHandCursor);
    setFocusPolicy(Qt::StrongFocus);
}

void Switch::paintEvent(QPaintEvent *)
{
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing);
    if (!isEnabled())
        p.setOpacity(.45);
    const QColor a = bits::accent(palette());
    QColor off = palette().color(QPalette::WindowText);
    off.setAlphaF(.12f);
    QColor edge = palette().color(QPalette::WindowText);
    edge.setAlphaF(hasFocus() ? .95f : .4f);
    p.setBrush(isChecked() ? a.darker(125) : off);
    p.setPen(QPen(isChecked() && !hasFocus() ? a.lighter(115) : edge, hasFocus() ? 1.6 : 1));
    p.drawRoundedRect(QRectF(rect()).adjusted(1, 1, -1, -1), 9, 9);
    QColor knob = palette().color(QPalette::WindowText);
    knob.setAlphaF(.62f);
    p.setPen(Qt::NoPen);
    p.setBrush(isChecked() ? QColor(Qt::white) : knob);
    p.drawEllipse(QPointF(isChecked() ? 26 : 10, 10), 6.5, 6.5);
}
