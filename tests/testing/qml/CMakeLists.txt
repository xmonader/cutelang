# The QML of a program under test: a module with a singleton, a component and
# context objects. The tests are declared one directory below the target.
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick QuickControls2)
qt_add_executable(panel)
cute_target_sources(panel main.cute model.cute)
set_source_files_properties(Shades.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
qt_add_qml_module(panel URI Panel VERSION 1.0 QML_FILES Main.qml Badge.qml Shades.qml Drag.qml)
target_link_libraries(panel PRIVATE Qt6::Quick Qt6::QuickControls2)
add_subdirectory(test)
