cmake_minimum_required(VERSION 3.21)
project(habits LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick QuickControls2)
qt_standard_project_setup(REQUIRES 6.5)
enable_testing()

qt_add_executable(habits)
cute_target_sources(habits main.cute controller.cute domain.cute clock.cute store.cute focus.cute)

set_source_files_properties(Theme.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
set_source_files_properties(Roles.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
qt_add_qml_module(habits
    URI Habits
    VERSION 1.0
    QML_FILES
        Main.qml
        HabitsPage.qml
        HabitForm.qml
        HabitCalendar.qml
        FocusPage.qml
        StatsPage.qml
        Theme.qml
        Roles.qml)
target_link_libraries(habits PRIVATE Qt6::Quick Qt6::QuickControls2)

cute_add_test(habits TARGET habits FILES test/domain_test.cute)
cute_add_test(habits TARGET habits FILES test/store_test.cute)
cute_add_test(habits TARGET habits FILES test/controller_test.cute)
cute_add_test(habits TARGET habits FILES test/focus_test.cute)
