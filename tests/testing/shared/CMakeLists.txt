# A shared library with `@qml` types: its QML plugin is a MODULE library, which
# neither the tests of the library nor an importer may link.
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick)

add_library(dials SHARED)
cute_target_sources(dials MODULE Dials dial.cute)
qt_add_qml_module(dials URI Dials VERSION 1.0 QML_FILES Knob.qml
  OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/qml/Dials")
target_link_libraries(dials PUBLIC Qt6::Quick)

qt_add_executable(gauge)
cute_target_sources(gauge gauge.cute USES dials)
target_link_libraries(gauge PRIVATE Qt6::Quick)

cute_add_test(dials TARGET dials FILES test/dial_test.cute)
cute_add_test(gauge TARGET gauge FILES test/gauge_test.cute)
