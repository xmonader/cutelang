# examples/09-qml-counter with qt_add_qml_module before cute_target_sources.
set(_example "${CMAKE_CURRENT_SOURCE_DIR}/../../../examples/09-qml-counter")
qt_add_executable(qml_order)
set_source_files_properties("${_example}/Main.qml" PROPERTIES QT_RESOURCE_ALIAS Main.qml)
qt_add_qml_module(qml_order URI Counter VERSION 1.0 QML_FILES "${_example}/Main.qml")
cute_target_sources(qml_order "${_example}/main.cute" "${_example}/counter.cute")
target_link_libraries(qml_order PRIVATE Qt6::Quick)
