#pragma once
#include <QWidget>

class LogPane;
class QPushButton;
class QLabel;
class QSplitter;
class Servers;
class ServerTable;
class QMenu;

class MainWindow : public QWidget
{
    Q_OBJECT
public:
    MainWindow(Servers *servers, QMenu *more);
    void raiseIt(const QString &key = {});

signals:
    void closed();

protected:
    void closeEvent(QCloseEvent *) override;

private:
    void update();
    void place(bool side);
    Servers *m_servers;
    ServerTable *m_table;
    LogPane *m_log;
    QSplitter *m_split;
    QPushButton *m_scan, *m_open, *m_restart, *m_edit;
    QLabel *m_problem;
    bool m_side = false;
};
