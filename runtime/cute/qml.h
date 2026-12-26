// What generated code needs when a program uses QML. Only such programs link
// QtQml.
#pragma once

#include <QtCore/QHash>
#include <QtCore/QVariant>
#include <QtQml/QJSEngine>
#include <QtQml/QJSValue>

#include <optional>
#include <type_traits>

namespace cute {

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
template <class T> QVariant to_qml(const std::optional<T> &value) {
    return value.has_value() ? to_qml(*value) : QVariant::fromValue(nullptr);
}
template <class T> QVariantMap to_qml(const QHash<QString, T> &map) {
    QVariantMap out;
    for (auto it = map.cbegin(); it != map.cend(); ++it) out.insert(it.key(), to_qml(it.value()));
    return out;
}

/// A value that QML writes. False, with a warning, when it is of another type.
template <class T> bool from_variant(QVariant value, T &out, const char *what) {
    if constexpr (std::is_same_v<T, QVariant>) {
        out = std::move(value);
    } else {
        const char *given = value.typeName();
        if (!value.convert(QMetaType::fromType<T>())) {
            qWarning("cute: %s cannot be set to this %s", what, given);
            return false;
        }
        out = value.value<T>();
    }
    return true;
}
/// JavaScript values arrive wrapped.
inline QVariant unwrapped(const QVariant &value) {
    return value.metaType() == QMetaType::fromType<QJSValue>() ? value.value<QJSValue>().toVariant() : value;
}
template <class T> bool from_qml(const QVariant &value, std::optional<T> &out, const char *what) {
    const QVariant plain = unwrapped(value);
    if (!plain.isValid() || plain.metaType() == QMetaType::fromType<std::nullptr_t>()) {
        out.reset();
        return true;
    }
    T inner{};
    if (!from_variant(plain, inner, what)) return false;
    out = std::move(inner);
    return true;
}
template <class T> bool from_qml(const QVariantMap &map, QHash<QString, T> &out, const char *what) {
    for (auto it = map.cbegin(); it != map.cend(); ++it) {
        T value{};
        if (!from_variant(unwrapped(it.value()), value, what)) return false;
        out.insert(it.key(), std::move(value));
    }
    return true;
}

} // namespace cute
