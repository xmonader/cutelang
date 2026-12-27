qt_add_library(qml_modules_gadgets STATIC)
cute_target_sources(qml_modules_gadgets MODULE Gadgets gadgets.cute)
qt_add_qml_module(qml_modules_gadgets URI Gadgets VERSION 1.0)
target_link_libraries(qml_modules_gadgets PUBLIC Qt6::Qml)

qt_add_executable(qml_modules)
cute_target_sources(qml_modules main.cute USES qml_modules_gadgets)
qt_add_qml_module(qml_modules URI Demo VERSION 1.0 QML_FILES Main.qml)
target_link_libraries(qml_modules PRIVATE Qt6::Quick)
