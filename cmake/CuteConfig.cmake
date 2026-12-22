# Cute CMake integration.

set(CUTE_SOURCE_DIR "${CMAKE_CURRENT_LIST_DIR}/..")
set(CUTE_RUNTIME_DIR "${CUTE_SOURCE_DIR}/runtime")
set(CUTE_BINDINGS_DIR "${CUTE_SOURCE_DIR}/bindings/qt6")

# Prefer the release compiler, fall back to the debug build.
if(NOT CUTE_COMPILER)
  if(EXISTS "${CUTE_SOURCE_DIR}/target/release/cutec")
    set(CUTE_COMPILER "${CUTE_SOURCE_DIR}/target/release/cutec")
  else()
    set(CUTE_COMPILER "${CUTE_SOURCE_DIR}/target/debug/cutec")
  endif()
endif()

# Make the QCoro shim visible when no system package provides QCoro6.
list(APPEND CMAKE_PREFIX_PATH "${CUTE_SOURCE_DIR}/cmake/qcoro-shim")

function(cute_target_sources target)
  set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen")
  file(MAKE_DIRECTORY "${_gen_dir}")
  set(_generated)
  foreach(_file IN LISTS ARGN)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_name "${_file}" NAME_WE)
    set(_h "${_gen_dir}/${_name}.h")
    set(_cpp "${_gen_dir}/${_name}.cpp")
    add_custom_command(
      OUTPUT "${_h}" "${_cpp}"
      COMMAND "${CUTE_COMPILER}" compile "${_abs}" --out-dir "${_gen_dir}"
              --bindings "${CUTE_BINDINGS_DIR}"
      DEPENDS "${_abs}" "${CUTE_COMPILER}"
      COMMENT "cutec: ${_file}"
      VERBATIM)
    list(APPEND _generated "${_h}" "${_cpp}")
  endforeach()
  target_sources(${target} PRIVATE ${_generated})
  target_include_directories(${target} PRIVATE "${_gen_dir}" "${CUTE_RUNTIME_DIR}")
  target_compile_features(${target} PUBLIC cxx_std_20)
endfunction()
