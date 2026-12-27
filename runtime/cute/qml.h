// What generated code needs when a program uses QML. Only such programs link
// QtQml.
#pragma once

#include <QtCore/QAssociativeIterable>
#include <QtCore/QFlags>
#include <QtCore/QHash>
#include <QtCore/QList>
#include <QtCore/QMetaEnum>
#include <QtCore/QSequentialIterable>
#include <QtCore/QVariant>
#include <QtQml/QJSEngine>
#include <QtQml/QJSValue>
#include <QtQml/QQmlListReference>

#include <algorithm>
#include <cmath>
#include <limits>
#include <optional>
#include <type_traits>
#include <utility>

namespace cute {

/// The last argument of the form of a signal that QML handles. It names the
/// object when that object's Cute code emits, and travels with the emission, so
/// emissions inside one another cannot be mistaken for each other. QML cannot
/// make one that names an object.
struct Origin {
    const QObject *object = nullptr;
};

/// A borrowed object on its way to QML. QML would take a parentless object that
/// a method returns as its own and collect it, so say that C++ owns it. An
/// object that QML already owns stays QML's.
template <class T> T *keep(T *object) {
    if (object != nullptr && QJSEngine::objectOwnership(object) != QJSEngine::JavaScriptOwnership)
        QJSEngine::setObjectOwnership(object, QJSEngine::CppOwnership);
    return object;
}

/// A method declared `-> owned T` that QML may call: QML owns the result. A
/// parentless object would be its own anyway, unless `keep` saw it earlier.
template <class T> T *give(T *object) {
    if (object != nullptr) QJSEngine::setObjectOwnership(object, QJSEngine::JavaScriptOwnership);
    return object;
}

/// The other end: a Cute caller of such a method owns the result.
template <class T> T *reclaim(T *object) {
    if (object != nullptr) QJSEngine::setObjectOwnership(object, QJSEngine::CppOwnership);
    return object;
}

// QML cannot read `std::optional` or `QHash`, so properties of those types go
// through a `QVariant` holding the value or null, and a `QVariantMap`.

template <class T> QVariant to_qml(const T &value) { return QVariant::fromValue(value); }
inline QVariant to_qml(const QVariant &value) { return value; }
template <class T> QVariant to_qml(const std::optional<T> &value);
// QML sees no array in a `QVariant` holding a list of an enum, so such a list
// goes element by element.
template <class T> constexpr bool holds_enum = std::is_enum_v<T>;
template <class T> constexpr bool holds_enum<QList<T>> = holds_enum<T>;
template <class T> QVariant to_qml(const QList<T> &list) {
    if constexpr (holds_enum<T>) {
        QVariantList out;
        for (const T &item : list) out.append(to_qml(item));
        return out;
    } else {
        return QVariant::fromValue(list);
    }
}
template <class T> QVariant to_qml(const std::optional<T> &value) {
    return value.has_value() ? to_qml(*value) : QVariant::fromValue(nullptr);
}
template <class T> QVariantMap to_qml(const QHash<QString, T> &map) {
    QVariantMap out;
    for (auto it = map.cbegin(); it != map.cend(); ++it) out.insert(it.key(), to_qml(it.value()));
    return out;
}

/// JavaScript values arrive wrapped.
inline QVariant unwrapped(const QVariant &value) {
    return value.metaType() == QMetaType::fromType<QJSValue>() ? value.value<QJSValue>().toVariant() : value;
}
/// JavaScript `null` or `undefined`.
inline bool is_null(const QVariant &value) {
    return !value.isValid() || value.metaType() == QMetaType::fromType<std::nullptr_t>();
}

/// The kind of a value in JavaScript's words, for messages.
inline const char *kind_of(const QVariant &value) {
    const QVariant plain = unwrapped(value);
    switch (plain.typeId()) {
    case QMetaType::UnknownType: return "undefined";
    case QMetaType::Nullptr: return "null";
    case QMetaType::Bool: return "boolean";
    case QMetaType::Int:
    case QMetaType::Double: return "number";
    case QMetaType::QString: return "string";
    case QMetaType::QVariantList: return "array";
    case QMetaType::QVariantMap: return "object";
    default: return plain.typeName();
    }
}

template <class T> constexpr bool is_flags = false;
template <class E> constexpr bool is_flags<QFlags<E>> = true;

/// The numbers that an enum of Qt or C++ can hold. Without a fixed underlying
/// type that is fewer than its integer type holds, and converting another
/// number is undefined.
template <class E> std::pair<qint64, qint64> enum_range() {
    using U = std::underlying_type_t<E>;
    const std::pair<qint64, qint64> whole{static_cast<qint64>(std::numeric_limits<U>::min()),
                                          static_cast<qint64>(std::numeric_limits<U>::max())};
    // Only an enum with a fixed underlying type can be written `E{0}`.
    if constexpr (requires { E{0}; }) {
        return whole;
    } else {
        QMetaEnum meta;
        if constexpr (QtPrivate::IsQEnumHelper<E>::Value) {
            meta = QMetaEnum::fromType<E>();
        } else if constexpr (QtPrivate::IsQEnumHelper<QFlags<E>>::Value) {
            meta = QMetaEnum::fromType<QFlags<E>>();
        }
        if (!meta.isValid()) return whole;
        qint64 low = 0;
        qint64 high = 0;
        for (int i = 0; i < meta.keyCount(); ++i) {
            const qint64 key = std::is_unsigned_v<U> ? static_cast<qint64>(static_cast<quint32>(meta.value(i)))
                                                     : static_cast<qint64>(meta.value(i));
            low = std::min(low, key);
            high = std::max(high, key);
        }
        // The smallest bit field that holds every case.
        qint64 size = 1;
        while (size - 1 < high || -size > (low < 0 ? low : -size)) size *= 2;
        return {low < 0 ? -size : 0, size - 1};
    }
}

/// An enum or `QFlags` from a number. For an enum of the program the number has
/// to be one of its cases.
template <class T> bool to_enum(const QVariant &value, T &out) {
    if (value.metaType() == QMetaType::fromType<bool>()) return false;
    constexpr bool ours = requires { cute_cases(T{}); };
    bool ok = false;
    const double number = value.toDouble(&ok);
    if (!ok) {
        // The name of a case of Qt, such as "Vertical".
        QVariant converted = value;
        if (ours || !converted.convert(QMetaType::fromType<T>())) return false;
        out = converted.value<T>();
        return true;
    }
    if (std::trunc(number) != number) return false;
    if constexpr (is_flags<T>) {
        if (number < std::numeric_limits<qint32>::min() || number > std::numeric_limits<quint32>::max()) return false;
        out = T::fromInt(static_cast<typename T::Int>(static_cast<qint64>(number)));
    } else {
        std::pair<qint64, qint64> range;
        if constexpr (ours) {
            range = {0, cute_cases(T{}) - 1};
        } else {
            range = enum_range<T>();
        }
        if (number < static_cast<double>(range.first) || number > static_cast<double>(range.second)) return false;
        out = static_cast<T>(static_cast<std::underlying_type_t<T>>(number));
    }
    return true;
}

// What QML passes, converted to the type Cute declares. False when it does not
// fit: QML itself would pass 0, "" or a default struct. `null_objects` says
// that the elements of a list or map are nullable objects.

template <class T> bool from_variant(const QVariant &given, T &out, bool null_objects);
template <class T> bool from_variant(const QVariant &given, std::optional<T> &out, bool null_objects);
template <class T> bool from_variant(const QVariant &given, QList<T> &out, bool null_objects);
template <class T> bool from_variant(const QVariant &given, QHash<QString, T> &out, bool null_objects);

template <class T> bool from_variant(const QVariant &given, T &out, bool null_objects) {
    QVariant value = unwrapped(given);
    if constexpr (std::is_same_v<T, QVariant>) {
        out = std::move(value);
        return true;
    } else {
        const QMetaType wanted = QMetaType::fromType<T>();
        if constexpr (std::is_pointer_v<T>) {
            const bool is_object = value.metaType().flags().testFlag(QMetaType::PointerToQObject);
            QObject *object = is_object ? value.value<QObject *>() : nullptr;
            out = qobject_cast<T>(object);
            if (object != nullptr) return out != nullptr;
            return null_objects && (is_object || is_null(value));
        } else {
            if (value.metaType() == wanted) {
                out = value.value<T>();
                return true;
            }
            // `null` is one of the values of a `QJsonValue`.
            if (is_null(value) && wanted.id() != QMetaType::QJsonValue) return false;
            if constexpr (std::is_same_v<T, bool>) {
                return false;
            } else if constexpr (std::is_enum_v<T> || is_flags<T>) {
                return to_enum(value, out);
            } else {
                if constexpr (std::is_arithmetic_v<T>) {
                    if (value.metaType() == QMetaType::fromType<bool>()) return false;
                }
                if constexpr (std::is_integral_v<T>) {
                    // Not rounded and not cut off.
                    bool ok = false;
                    const double number = value.toDouble(&ok);
                    const double low = static_cast<double>(std::numeric_limits<T>::min());
                    const double high = static_cast<double>(std::numeric_limits<T>::max());
                    if (!ok || std::trunc(number) != number || number < low || number >= high + 1.0) return false;
                }
                if constexpr (std::is_same_v<T, float>) {
                    // Not turned into infinity.
                    bool ok = false;
                    const double number = value.toDouble(&ok);
                    if (ok && std::isfinite(number) && std::abs(number) > std::numeric_limits<float>::max())
                        return false;
                }
                if constexpr (std::is_same_v<T, QString>) {
                    // A list of one string would convert to that string.
                    if (value.canConvert<QVariantList>() || value.canConvert<QVariantMap>()) return false;
                }
                if (!value.convert(wanted)) return false;
                out = value.value<T>();
                return true;
            }
        }
    }
}
template <class T> bool from_variant(const QVariant &given, std::optional<T> &out, bool null_objects) {
    const QVariant value = unwrapped(given);
    if (is_null(value)) {
        out.reset();
        return true;
    }
    T inner{};
    if (!from_variant(value, inner, null_objects)) return false;
    out = std::move(inner);
    return true;
}
template <class T> bool from_variant(const QVariant &given, QList<T> &out, bool null_objects) {
    const QVariant value = unwrapped(given);
    if (value.metaType() == QMetaType::fromType<QList<T>>()) {
        out = value.value<QList<T>>();
        return true;
    }
    // A list property of QML itself, such as `children`.
    if (value.metaType() == QMetaType::fromType<QQmlListReference>()) {
        const auto list = value.value<QQmlListReference>();
        out.clear();
        for (qsizetype i = 0; i < list.count(); ++i) {
            T element{};
            if (!from_variant(QVariant::fromValue(list.at(i)), element, null_objects)) return false;
            out.append(std::move(element));
        }
        return true;
    }
    // Qt also sees strings as sequences.
    const int type = value.typeId();
    if (type == QMetaType::QString || type == QMetaType::QByteArray || !value.canConvert<QSequentialIterable>())
        return false;
    out.clear();
    const auto items = value.value<QSequentialIterable>();
    for (const QVariant &item : items) {
        T element{};
        if (!from_variant(item, element, null_objects)) return false;
        out.append(std::move(element));
    }
    return true;
}
template <class T> bool from_variant(const QVariant &given, QHash<QString, T> &out, bool null_objects) {
    const QVariant value = unwrapped(given);
    if (!value.canConvert<QAssociativeIterable>()) return false;
    out.clear();
    const QVariantMap map = value.toMap();
    for (auto it = map.cbegin(); it != map.cend(); ++it) {
        T element{};
        if (!from_variant(it.value(), element, null_objects)) return false;
        out.insert(it.key(), std::move(element));
    }
    return true;
}


/// `keep`, `give` and the null test for a list and a map of objects.
template <class T> QList<T *> keep_all(QList<T *> objects) {
    for (T *object : std::as_const(objects)) keep(object);
    return objects;
}
template <class K, class T> QHash<K, T *> keep_all(QHash<K, T *> objects) {
    for (T *object : std::as_const(objects)) keep(object);
    return objects;
}
template <class T> QList<T *> give_all(QList<T *> objects) {
    for (T *object : std::as_const(objects)) give(object);
    return objects;
}
template <class T> QList<T *> reclaim_all(QList<T *> objects) {
    for (T *object : std::as_const(objects)) reclaim(object);
    return objects;
}
template <class T> QList<Checked<T>> reclaim_all(QList<Checked<T>> objects) {
    for (const Checked<T> &object : std::as_const(objects)) reclaim(static_cast<T *>(object));
    return objects;
}
template <class T> bool has_null(const QList<T *> &objects) { return objects.contains(nullptr); }
template <class K, class T> bool has_null(const QHash<K, T *> &objects) {
    for (const T *object : objects) {
        if (object == nullptr) return true;
    }
    return false;
}

/// A value that QML writes to a property. False, with a warning, when it does
/// not fit.
template <class T> bool from_qml(const QVariant &value, T &out, const char *what) {
    if (from_variant(value, out, false)) return true;
    qWarning("cute: %s cannot be set to this %s", what, kind_of(value));
    return false;
}

/// A call from QML passed a value that does not fit: the caller gets a
/// JavaScript error, and the method does not run.
inline void refuse(const QObject *object, const char *what, const QVariant &value) {
    const QString message = QStringLiteral("cute: %1 cannot take this %2")
                                .arg(QLatin1String(what), QLatin1String(kind_of(value)));
    if (QJSEngine *engine = qjsEngine(object)) {
        engine->throwError(QJSValue::TypeError, message);
    } else {
        qWarning("%s", qUtf8Printable(message));
    }
}

} // namespace cute
