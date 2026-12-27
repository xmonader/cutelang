cmake_minimum_required(VERSION 3.21)
project(flow_layout LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
qt_add_executable(flow_layout)
cute_target_sources(flow_layout flow.cute main.cute)
target_link_libraries(flow_layout PRIVATE Qt6::Widgets)

