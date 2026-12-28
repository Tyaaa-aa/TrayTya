#pragma once
#include <QAbstractButton>
#include <QIcon>

class QPushButton;

namespace bits {
// From a file, an icon theme's name, or else a coloured tile with the first letter.
QIcon icon(const QString &from, const QString &name);
QColor accent(const QPalette &p);
QColor accentText(const QPalette &p);
QColor faint(const QPalette &p);
enum Tone { Good, Bad, Idle, Wait };
QColor tone(Tone t, const QPalette &p);
QPixmap dot(const QColor &c, qreal ratio, int box = 8);
QIcon tray(bool on, const QPalette &p);
// Makes it the one coloured button of the window.
void prominent(QPushButton *b);
}

// An on/off switch in the desktop's own accent colour.
class Switch : public QAbstractButton
{
public:
    explicit Switch(QWidget *parent = nullptr);
    QSize sizeHint() const override { return {36, 20}; }

protected:
    void paintEvent(QPaintEvent *) override;
    // The answer decides what it shows, not the click.
    void nextCheckState() override {}
};
