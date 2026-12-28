#pragma once
#include "servers.h"
#include <QWidget>

class QLabel;
class QLineEdit;
class QPlainTextEdit;
class QProcess;
class QToolButton;
class QBoxLayout;

class LogPane : public QWidget
{
    Q_OBJECT
public:
    explicit LogPane(QWidget *parent = nullptr);
    ~LogPane() override;
    void show(const Item *item);
    void setAtSide(bool side);

signals:
    void moveAsked();

private:
    void read();
    void stop();
    void hint(const QString &text);
    void find(bool next);
    QString m_key, m_empty;
    bool m_hint = false;
    QByteArray m_rest;
    QProcess *m_follow = nullptr;
    QLabel *m_name;
    QLineEdit *m_search;
    QPlainTextEdit *m_text;
    QToolButton *m_move;
    QBoxLayout *m_all, *m_bar;
};
