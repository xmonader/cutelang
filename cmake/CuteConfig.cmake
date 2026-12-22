# Cute CMake integration.
#
#   find_package(Cute REQUIRED)
#   cute_target_sources(<target> main.cute window.cute ...)
#
# All files of one call form one module: they see each other's declarations.
# -DCUTE_CHECKED=ON adds run-time checks for deleted objects and narrowing.

set(CUTE_SOURCE_DIR "${CMAKE_CURRENT_LIST_DIR}/..")
set(CUTE_RUNTIME_DIR "${CUTE_SOURCE_DIR}/runtime")
set(CUTE_BINDINGS_DIR "${CUTE_SOURCE_DIR}/bindings/qt6")
option(CUTE_CHECKED "Compile Cute code with run-time checks" OFF)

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

function(cute_target_sources target)
  set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${target}")
  file(MAKE_DIRECTORY "${_gen_dir}")
  set(_sources)
  set(_generated)
  foreach(_file IN LISTS ARGN)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_name "${_file}" NAME_WLE)
    list(APPEND _sources "${_abs}")
    list(APPEND _generated "${_gen_dir}/${_name}.cute.h" "${_gen_dir}/${_name}.cute.cpp")
  endforeach()
  set(_flags --bindings "${CUTE_BINDINGS_DIR}")
  if(CUTE_CHECKED)
    list(APPEND _flags --checked)
  endif()
  file(GLOB _bindings CONFIGURE_DEPENDS "${CUTE_BINDINGS_DIR}/*.qapi")
  add_custom_command(
    OUTPUT ${_generated}
    COMMAND "${CUTE_COMPILER}" compile ${_sources} --out-dir "${_gen_dir}" ${_flags}
    DEPENDS ${_sources} ${_bindings} "${CUTE_COMPILER}"
    COMMENT "cutec: ${target}"
    VERBATIM)
  target_sources(${target} PRIVATE ${_generated})
  target_include_directories(${target} PRIVATE "${_gen_dir}" "${CUTE_RUNTIME_DIR}")
  target_compile_features(${target} PUBLIC cxx_std_20)
  # `Int` arithmetic wraps around instead of being undefined.
  target_compile_options(${target} PRIVATE $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
endfunction()
