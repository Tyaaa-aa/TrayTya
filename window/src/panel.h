#pragma once
#include <QElapsedTimer>
#include <QWidget>

class QLabel;
class QVBoxLayout;
class Servers;
struct Item;

// The small panel that opens from the tray icon.
class Panel : public QWidget
{
    Q_OBJECT
public:
    explicit Panel(Servers *servers);
    void toggle();

signals:
    void windowAsked(const QString &key);

protected:
    void paintEvent(QPaintEvent *) override;
    void keyPressEvent(QKeyEvent *) override;
    bool event(QEvent *) override;

private:
    void fill();
    void readLog();
    Servers *m_servers;
    QVBoxLayout *m_cards;
    QLabel *m_count, *m_more, *m_lines = nullptr;
    QWidget *m_foot;
    QString m_open, m_openName;
    QStringList m_shape;
    QHash<QString, QWidget *> m_rows;
    QElapsedTimer m_hidden;
    bool m_reading = false;
};
