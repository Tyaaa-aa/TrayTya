#include "dialogs.h"
#include "bits.h"
#include <QCheckBox>
#include <QDialogButtonBox>
#include <QDir>
#include <QFileDialog>
#include <QFontDatabase>
#include <QFormLayout>
#include <QHeaderView>
#include <QIntValidator>
#include <QJsonArray>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QTreeWidget>
#include <QVBoxLayout>

EditDialog::EditDialog(const Item &i, bool existing, QWidget *parent) : QDialog(parent), m_id(existing ? i.key : QString())
{
    setWindowTitle(existing ? "Edit " + i.name : "Add server");
    auto *form = new QFormLayout;
    form->setFieldGrowthPolicy(QFormLayout::ExpandingFieldsGrow);
    auto line = [&](const QString &label, const QString &value, const QString &hint, const std::function<QString(QLineEdit *)> &browse = {}) {
        auto *e = new QLineEdit(value);
        e->setPlaceholderText(hint);
        e->setAccessibleName(label);
        if (!browse) {
            form->addRow(label, e);
            return e;
        }
        auto *row = new QHBoxLayout;
        auto *b = new QPushButton("Browse");
        b->setAutoDefault(false);
        connect(b, &QPushButton::clicked, this, [=] {
            if (const QString f = browse(e); !f.isEmpty())
                e->setText(f);
        });
        row->addWidget(e);
        row->addWidget(b);
        form->addRow(label, row);
        return e;
    };
    m_name = line("Name", i.name, "My website");
    m_folder = line("Folder", i.folder, "Where the command runs", [this](QLineEdit *e) {
        return QFileDialog::getExistingDirectory(this, "Folder", e->text().isEmpty() ? QDir::homePath() : e->text());
    });
    m_command = line("Command", i.command, "npm run dev");
    m_command->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    m_port = line("Port", i.port ? QString::number(i.port) : QString(), "3000");
    m_port->setValidator(new QIntValidator(1, 65535, m_port));
    // An address that only follows from the port is left out, so that it goes on following it.
    const QString url = i.raw["url"].toString();
    const bool own = i.port == 0 || !QStringList{QString("http://localhost:%1").arg(i.port), QString("http://127.0.0.1:%1").arg(i.port)}.contains(url);
    m_url = line("Address", own ? url : QString(), "http://localhost and the port, if left empty");
    m_log = line("Extra log file", i.raw["log_file"].toString(), "Only if it writes one of its own", [this](QLineEdit *) {
        return QFileDialog::getOpenFileName(this, "Log file", m_folder->text());
    });
    m_icon = line("Icon", QString(), existing ? "Leave empty to keep the one it has" : "Its own icon, if left empty", [this](QLineEdit *) {
        return QFileDialog::getOpenFileName(this, "Icon", m_folder->text(), "Pictures (*.png *.svg *.ico *.jpg *.webp)");
    });
    // A container is started by Docker, so there is no command or folder to change.
    for (auto *e : {m_folder, m_command, m_log})
        e->setEnabled(!(existing && i.container));

    auto *all = new QVBoxLayout(this);
    all->addLayout(form);
    if (const auto kept = i.raw["settings"].toArray(); existing && !kept.isEmpty()) {
        QStringList names;
        for (const auto &v : kept)
            names << v.toString();
        auto *l = new QLabel("It also starts with these saved settings: " + names.join(", "));
        l->setTextFormat(Qt::PlainText);
        l->setWordWrap(true);
        all->addWidget(l);
    }
    if (!existing) {
        m_start = new QCheckBox("Start it now");
        m_start->setChecked(true);
        all->addWidget(m_start);
    } else if (i.up()) {
        all->addWidget(new QLabel("Changes to the command take effect at the next start."));
    }
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Cancel);
    m_save = buttons->addButton(existing ? "Save" : "Add server", QDialogButtonBox::AcceptRole);
    all->addWidget(buttons);
    m_save->setDefault(true);
    connect(buttons, &QDialogButtonBox::accepted, this, &QDialog::accept);
    connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::reject);
    for (auto *e : {m_name, m_folder, m_command, m_port})
        connect(e, &QLineEdit::textChanged, this, &EditDialog::check);
    check();
    resize(560, sizeHint().height());
}

void EditDialog::check()
{
    const bool folder = !m_folder->isEnabled() || QFileInfo(m_folder->text()).isDir();
    const bool command = !m_command->isEnabled() || !m_command->text().trimmed().isEmpty();
    m_save->setEnabled(!m_name->text().trimmed().isEmpty() && folder && command && (m_port->text().isEmpty() || m_port->hasAcceptableInput()));
    m_save->setToolTip(m_save->isEnabled() ? QString() : "It needs a name, a folder that exists and a command.");
}

bool EditDialog::startNow() const { return m_start && m_start->isChecked(); }

QJsonObject EditDialog::form() const
{
    QJsonObject o{{"id", m_id}, {"name", m_name->text().trimmed()}, {"folder", m_folder->text()}, {"command", m_command->text().trimmed()},
        {"url", m_url->text()}, {"log_file", m_log->text()}};
    if (!m_port->text().isEmpty())
        o["port"] = m_port->text().toInt();
    if (!m_icon->text().isEmpty())
        o["icon"] = m_icon->text();
    return o;
}

TakeOverDialog::TakeOverDialog(const QList<Item> &items, QWidget *parent) : QDialog(parent)
{
    setWindowTitle("Take over");
    auto *all = new QVBoxLayout(this);
    auto *text = new QLabel("TrayTya looks after these from now on, so you can stop, start and read them here. "
                            "They keep running: nothing is restarted now.");
    text->setWordWrap(true);
    all->addWidget(text);
    m_list = new QTreeWidget;
    m_list->setColumnCount(3);
    m_list->setHeaderLabels({"Name", "What it is", "If you restart it later"});
    m_list->setRootIsDecorated(false);
    m_list->setIconSize({22, 22});
    m_list->setWordWrap(true);
    m_list->header()->setStretchLastSection(true);
    for (const Item &i : items) {
        auto *r = new QTreeWidgetItem(m_list);
        r->setText(0, i.name);
        r->setIcon(0, i.icon);
        r->setText(1, i.what);
        QString why = i.container ? "Docker keeps its data as it is set up." : i.verdictText;
        if (!i.container && !i.reasons.isEmpty())
            why += ". " + i.reasons.join(" ");
        r->setText(2, why);
        r->setData(0, Qt::UserRole, i.key);
        // Anything that could not be judged is left for the person to decide.
        r->setCheckState(0, items.size() == 1 || (i.container || i.verdict != "check") ? Qt::Checked : Qt::Unchecked);
    }
    m_list->setColumnWidth(0, 230);
    m_list->setColumnWidth(1, 110);
    all->addWidget(m_list);
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Cancel);
    auto *ok = buttons->addButton("Take over", QDialogButtonBox::AcceptRole);
    all->addWidget(buttons);
    ok->setDefault(true);
    connect(buttons, &QDialogButtonBox::accepted, this, &QDialog::accept);
    connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::reject);
    connect(m_list, &QTreeWidget::itemChanged, this, [=, this] { ok->setEnabled(!chosen().isEmpty()); });
    resize(720, qBound(240, 170 + int(items.size()) * 44, 560));
}

QStringList TakeOverDialog::chosen() const
{
    QStringList keys;
    for (int n = 0; n < m_list->topLevelItemCount(); n++)
        if (auto *r = m_list->topLevelItem(n); r->checkState(0) == Qt::Checked)
            keys << r->data(0, Qt::UserRole).toString();
    return keys;
}
