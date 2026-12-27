# Cute CMake integration.
#
#   find_package(Cute REQUIRED)
#   cute_target_sources(<target> main.cute window.cute ...)
#
# All files of one call form one module: they see each other's declarations.
#
#   enable_testing()
#   cute_add_test(<name> TARGET <executable> FILES test/window_test.cute ...
#                 [HELPERS test/fakes.cute ...])
#
# Each file of FILES becomes a Qt Test executable `<name>.<file>`, built with the
# .cute files of the executable but without its `fn main`, and with the files of
# HELPERS. Every `test` in it is a CTest test `<name>.<file>.<test>`;
# `cmake --build <dir> --target check` builds and runs all of them. Call it after
# `target_link_libraries` and `qt_add_qml_module`.
# -DCUTE_CHECKED=ON adds run-time checks for deleted objects and narrowing.

set(CUTE_SOURCE_DIR "${CMAKE_CURRENT_LIST_DIR}/..")
set(CUTE_RUNTIME_DIR "${CUTE_SOURCE_DIR}/runtime")
set(CUTE_BINDINGS_DIR "${CUTE_SOURCE_DIR}/bindings/qt6")
option(CUTE_CHECKED "Compile Cute code with run-time checks" OFF)
option(CUTE_PRECOMPILE_HEADERS "Precompile cute/runtime.h for programs of four files or more" ON)

# Prefer the release compiler, fall back to the debug build.
if(NOT CUTE_COMPILER)
  if(EXISTS "${CUTE_SOURCE_DIR}/target/release/cutec")
    set(CUTE_COMPILER "${CUTE_SOURCE_DIR}/target/release/cutec")
  else()
    set(CUTE_COMPILER "${CUTE_SOURCE_DIR}/target/debug/cutec")
  endif()
endif()

# find_package(QCoro6) falls back to a pinned download.
list(APPEND CMAKE_MODULE_PATH "${CMAKE_CURRENT_LIST_DIR}/modules")

# The options of every run of cutec, and the files they make it read.
function(_cute_flags flags bindings)
  set(_flags --bindings "${CUTE_BINDINGS_DIR}")
  if(CUTE_CHECKED)
    list(APPEND _flags --checked)
  endif()
  file(GLOB _bindings CONFIGURE_DEPENDS "${CUTE_BINDINGS_DIR}/*.qapi")
  set(${flags} "${_flags}" PARENT_SCOPE)
  set(${bindings} "${_bindings}" PARENT_SCOPE)
endfunction()

# The name of the generated files of a source. cutec renames them the same way.
function(_cute_stem out source)
  get_filename_component(_name "${source}" NAME_WLE)
  if(_name MATCHES "^(ui|moc|qrc)_")
    set(_name "cute_${_name}")
  endif()
  set(${out} "${_name}" PARENT_SCOPE)
endfunction()

# Every generated file includes the runtime, which includes much of Qt Core.
# Precompiling it costs about what it saves on two files, so small programs do
# without.
function(_cute_precompile target sources)
  list(LENGTH sources _count)
  if(CUTE_PRECOMPILE_HEADERS AND _count GREATER_EQUAL 4)
    target_precompile_headers(${target} PRIVATE "$<$<COMPILE_LANGUAGE:CXX>:<cute/runtime.h$<ANGLE-R>>")
  endif()
endfunction()

function(cute_target_sources target)
  set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${target}")
  file(MAKE_DIRECTORY "${_gen_dir}")
  set(_sources)
  set(_generated)
  foreach(_file IN LISTS ARGN)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    _cute_stem(_name "${_file}")
    list(APPEND _sources "${_abs}")
    list(APPEND _generated "${_gen_dir}/${_name}.cute.h" "${_gen_dir}/${_name}.cute.cpp")
  endforeach()
  _cute_flags(_flags _bindings)
  add_custom_command(
    OUTPUT ${_generated}
    COMMAND "${CUTE_COMPILER}" compile ${_sources} --out-dir "${_gen_dir}" ${_flags}
    DEPENDS ${_sources} ${_bindings} "${CUTE_COMPILER}"
    COMMENT "cutec: ${target}"
    VERBATIM)
  set_property(TARGET ${target} APPEND PROPERTY CUTE_SOURCES ${_sources})
  target_sources(${target} PRIVATE ${_generated})
  target_include_directories(${target} PRIVATE "${_gen_dir}" "${CUTE_RUNTIME_DIR}")
  target_compile_features(${target} PUBLIC cxx_std_20)
  # `Int` arithmetic wraps around instead of being undefined.
  target_compile_options(${target} PRIVATE $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
  get_target_property(_all ${target} CUTE_SOURCES)
  get_target_property(_done ${target} CUTE_PRECOMPILED)
  if(NOT _done)
    list(LENGTH _all _count)
    if(_count GREATER_EQUAL 4)
      _cute_precompile(${target} "${_all}")
      set_property(TARGET ${target} PROPERTY CUTE_PRECOMPILED TRUE)
    endif()
  endif()
endfunction()

include("${CMAKE_CURRENT_LIST_DIR}/CuteTest.cmake")
