#pragma once
#include "servers.h"
#include <QTreeWidget>

class ServerTable : public QTreeWidget
{
    Q_OBJECT
public:
    ServerTable(Servers *servers, QWidget *parent = nullptr);
    QString current() const;
    void choose(const QString &key);

signals:
    void chosen();

private:
    void fill();
    void build();
    void write(QTreeWidgetItem *row, const Item &i);
    void menu(const QPoint &at);
    Servers *m_servers;
    QStringList m_shape;
    QHash<QString, QTreeWidgetItem *> m_rows;
    QTreeWidgetItem *m_quiet = nullptr;
    QString m_wanted;
    bool m_open = false, m_filling = false;
};
