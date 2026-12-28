# Makes the declarations of QtSql.qapi visible to the targets of this directory.
#
# cutec has no module `Qt.Sql` yet (crates/cutec/src/symbols.rs lists the
# modules it knows), so `import Qt.Sql` is refused. Until that line exists, this
# file builds a copy of the bindings in which QtCoreExtra.qapi, which cutec
# always loads, also holds QtSql.qapi. Include it after find_package(Cute); the
# sources write no import for SQL, and targets link Qt6::Sql themselves.
set(_cute_sql_from "${CUTE_BINDINGS_DIR}")
set(_cute_sql_to "${CMAKE_CURRENT_BINARY_DIR}/cute-sql-bindings")
file(MAKE_DIRECTORY "${_cute_sql_to}")
file(GLOB _cute_sql_files CONFIGURE_DEPENDS "${_cute_sql_from}/*.qapi")
foreach(_file IN LISTS _cute_sql_files)
  get_filename_component(_name "${_file}" NAME)
  file(READ "${_file}" _text)
  if(_name STREQUAL "QtCoreExtra.qapi")
    file(READ "${_cute_sql_from}/QtSql.qapi" _sql)
    string(APPEND _text "\n${_sql}")
  endif()
  # Written only when it changes, so that a new configure recompiles nothing.
  file(WRITE "${_cute_sql_to}.tmp" "${_text}")
  file(COPY_FILE "${_cute_sql_to}.tmp" "${_cute_sql_to}/${_name}" ONLY_IF_DIFFERENT)
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${_file}")
endforeach()
file(REMOVE "${_cute_sql_to}.tmp")
set(CUTE_BINDINGS_DIR "${_cute_sql_to}")
