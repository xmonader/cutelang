// What generated code needs when a program uses QML. Only such programs link
// QtQml.
#pragma once

#include <QtQml/QJSEngine>

namespace cute {

/// A borrowed object on its way to QML. QML would take a parentless object that
/// a method returns as its own and collect it, so say that C++ owns it. An
/// object that QML already owns stays QML's.
template <class T> T *keep(T *object) {
    if (object != nullptr && QJSEngine::objectOwnership(object) != QJSEngine::JavaScriptOwnership)
        QJSEngine::setObjectOwnership(object, QJSEngine::CppOwnership);
    return object;
}

} // namespace cute
