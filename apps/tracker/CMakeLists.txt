cmake_minimum_required(VERSION 3.21)
project(tracker LANGUAGES CXX)

find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Network Widgets Qml Quick QuickControls2)
find_package(QCoro6 REQUIRED COMPONENTS Core Network)
qt_standard_project_setup(REQUIRES 6.5)
enable_testing()

# STATIC or SHARED; both are tested.
set(TRACKER_LIBRARY_TYPE STATIC CACHE STRING "How the module libraries are built")

add_subdirectory(models)
add_subdirectory(storage)
add_subdirectory(server)
add_subdirectory(dashboard)
add_subdirectory(app)
