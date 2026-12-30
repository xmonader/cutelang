// The calls that add a named SQL connection or remove one. Qt takes a
// connection away when its name is added again or removed, and deletes its
// driver there and then, also under a query that another thread runs on it. So
// a job may only touch the names that it added, and nobody else may touch those.
// Each check and the call it guards happen under one lock.
#pragma once

#include <QtCore/QByteArray>
#include <QtCore/QHash>
#include <QtCore/QString>
#include <QtSql/QSqlDatabase>

#include <mutex>

#include "cute/job.h"

namespace cute::sql {

/// The names that jobs added, each with the number of its job.
struct Names {
    // Recursive: deleting a driver can run code that adds or removes.
    std::recursive_mutex mutex;
    QHash<QString, std::uint64_t> owners;
};

CUTE_ONE_PER_PROCESS inline Names &names() {
    // Never destroyed: a job that does not stop may use it while the process ends.
    static Names *const value = new Names;
    return *value;
}

/// With the lock held: ends the program when the caller may not `verb` the name.
inline void claim(const QString &name, const char *verb) {
    Names &all = names();
    // A name that no connection has is anyone's to add.
    if (!QSqlDatabase::contains(name)) {
        all.owners.remove(name);
        return;
    }
    const std::uint64_t job = jobs::number();
    const std::uint64_t owner = all.owners.value(name, 0);
    if (owner == job) return;
    const QByteArray quoted = '"' + name.toUtf8() + '"';
    QByteArray why;
    if (job == 0) {
        why = QByteArray("cannot ") + verb + " the SQL connection " + quoted + ": a job added it, and only that job may";
    } else {
        why = QByteArray("a job cannot ") + verb + " the SQL connection " + quoted +
              (QByteArray(verb) == "add" ? ": the name is in use, and this job did not add it" : ": it did not add it");
    }
    fail(why.constData());
}

/// With the lock held: the name is the caller's from now on.
inline void keep(const QString &name) {
    if (jobs::number() == 0) {
        names().owners.remove(name);
    } else {
        names().owners.insert(name, jobs::number());
    }
}

inline QString default_name() { return QString::fromLatin1(QSqlDatabase::defaultConnection); }

/// `QSqlDatabase::addDatabase`, of a driver's name or of a driver.
template <class Driver> QSqlDatabase add_from(Driver driver, const QString &name) {
    const std::lock_guard<std::recursive_mutex> lock(names().mutex);
    claim(name, "add");
    QSqlDatabase made = QSqlDatabase::addDatabase(driver, name);
    keep(name);
    return made;
}

inline QSqlDatabase add(const QString &type, const QString &name = default_name()) {
    return add_from<const QString &>(type, name);
}

inline QSqlDatabase add(QSqlDriver *driver, const QString &name = default_name()) {
    return add_from<QSqlDriver *>(driver, name);
}

/// `QSqlDatabase::removeDatabase`.
inline void remove(const QString &name) {
    const std::lock_guard<std::recursive_mutex> lock(names().mutex);
    claim(name, "remove");
    names().owners.remove(name);
    QSqlDatabase::removeDatabase(name);
}

/// `QSqlDatabase::cloneDatabase` of a connection the caller holds.
inline QSqlDatabase clone(const QSqlDatabase &other, const QString &name) {
    const std::lock_guard<std::recursive_mutex> lock(names().mutex);
    claim(name, "add");
    QSqlDatabase made = QSqlDatabase::cloneDatabase(other, name);
    keep(name);
    return made;
}

/// `QSqlDatabase::cloneDatabase` of a named connection, whose settings are read.
inline QSqlDatabase clone(const QString &other, const QString &name) {
    const std::lock_guard<std::recursive_mutex> lock(names().mutex);
    claim(other, "clone");
    claim(name, "add");
    QSqlDatabase made = QSqlDatabase::cloneDatabase(other, name);
    keep(name);
    return made;
}

} // namespace cute::sql
