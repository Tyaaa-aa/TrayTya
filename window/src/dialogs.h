#pragma once
#include "servers.h"
#include <QDialog>

class QCheckBox;
class QLineEdit;
class QTreeWidget;

class EditDialog : public QDialog
{
    Q_OBJECT
public:
    EditDialog(const Item &item, bool existing, QWidget *parent);
    QJsonObject form() const;
    bool startNow() const;

private:
    void check();
    QString m_id;
    QLineEdit *m_name, *m_folder, *m_command, *m_port, *m_url, *m_log, *m_icon;
    QCheckBox *m_start = nullptr;
    QPushButton *m_save;
};

class TakeOverDialog : public QDialog
{
    Q_OBJECT
public:
    TakeOverDialog(const QList<Item> &items, QWidget *parent);
    QStringList chosen() const;

private:
    QTreeWidget *m_list;
};
