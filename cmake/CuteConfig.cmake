# Cute CMake integration.
#
#   find_package(Cute REQUIRED)
#   cute_target_sources(<target> main.cute window.cute ...)
#
# All files of one call form one module: they see each other's declarations.
#
#   enable_testing()
#   cute_add_test(<name> TARGET <executable> FILES test/window_test.cute ...)
#
# Each file of FILES becomes a Qt Test executable `<name>.<file>`, built with the
# .cute files of the executable but without its `fn main`. Every `test` in it is
# a CTest test `<name>.<file>.<test>`; `cmake --build <dir> --target check`
# builds and runs all of them. Call it after `target_link_libraries`.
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
  set_property(TARGET ${target} APPEND PROPERTY CUTE_SOURCES ${_sources})
  target_sources(${target} PRIVATE ${_generated})
  target_include_directories(${target} PRIVATE "${_gen_dir}" "${CUTE_RUNTIME_DIR}")
  target_compile_features(${target} PUBLIC cxx_std_20)
  # `Int` arithmetic wraps around instead of being undefined.
  target_compile_options(${target} PRIVATE $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
endfunction()

function(cute_add_test name)
  cmake_parse_arguments(PARSE_ARGV 1 _arg "" "TARGET" "FILES")
  if(NOT _arg_TARGET OR NOT _arg_FILES OR _arg_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "usage: cute_add_test(<name> TARGET <executable> FILES <test.cute>...)")
  endif()
  if(NOT TARGET ${_arg_TARGET})
    message(FATAL_ERROR "cute_add_test: there is no target `${_arg_TARGET}`")
  endif()
  get_target_property(_type ${_arg_TARGET} TYPE)
  if(NOT _type STREQUAL "EXECUTABLE")
    message(FATAL_ERROR "cute_add_test: `${_arg_TARGET}` is not an executable; libraries cannot be tested yet")
  endif()
  get_target_property(_app ${_arg_TARGET} CUTE_SOURCES)
  if(NOT _app)
    message(FATAL_ERROR "cute_add_test: call cute_target_sources(${_arg_TARGET} ...) first")
  endif()
  if(NOT CMAKE_TESTING_ENABLED)
    message(FATAL_ERROR "cute_add_test: call enable_testing() in the top CMakeLists.txt first")
  endif()

  find_package(Qt6 REQUIRED COMPONENTS Test)
  set(_flags --bindings "${CUTE_BINDINGS_DIR}")
  if(CUTE_CHECKED)
    list(APPEND _flags --checked)
  endif()
  file(GLOB _bindings CONFIGURE_DEPENDS "${CUTE_BINDINGS_DIR}/*.qapi")

  foreach(_file IN LISTS _arg_FILES)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_stem "${_file}" NAME_WLE)
    set(_exe "${name}.${_stem}")
    set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_exe}")
    file(MAKE_DIRECTORY "${_gen_dir}")
    set(_generated)
    foreach(_source IN LISTS _app _abs)
      get_filename_component(_name "${_source}" NAME_WLE)
      list(APPEND _generated "${_gen_dir}/${_name}.cute.h" "${_gen_dir}/${_name}.cute.cpp")
    endforeach()
    add_custom_command(
      OUTPUT ${_generated}
      COMMAND "${CUTE_COMPILER}" compile ${_app} --test "${_abs}" --out-dir "${_gen_dir}" ${_flags}
      DEPENDS ${_app} "${_abs}" ${_bindings} "${CUTE_COMPILER}"
      COMMENT "cutec: ${_exe}"
      VERBATIM)

    add_executable(${_exe} ${_generated})
    set_target_properties(${_exe} PROPERTIES AUTOMOC ON)
    target_include_directories(${_exe} PRIVATE "${_gen_dir}" "${CUTE_RUNTIME_DIR}"
      $<TARGET_PROPERTY:${_arg_TARGET},INCLUDE_DIRECTORIES>)
    target_compile_features(${_exe} PRIVATE cxx_std_20)
    target_compile_definitions(${_exe} PRIVATE $<TARGET_PROPERTY:${_arg_TARGET},COMPILE_DEFINITIONS>)
    target_compile_options(${_exe} PRIVATE $<TARGET_PROPERTY:${_arg_TARGET},COMPILE_OPTIONS>
      $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
    target_link_libraries(${_exe} PRIVATE $<TARGET_PROPERTY:${_arg_TARGET},LINK_LIBRARIES> Qt6::Test)
    # `async test` needs QCoro even when the app does not.
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${_abs}")
    file(STRINGS "${_abs}" _async REGEX "async[ \t]+(test|fn)")
    if(_async)
      find_package(QCoro6 REQUIRED COMPONENTS Core)
      target_link_libraries(${_exe} PRIVATE QCoro::Core)
    endif()

    # The tests of an executable are listed by running it after each build.
    set(_list "${CMAKE_CURRENT_BINARY_DIR}/${_exe}_tests.cmake")
    add_custom_command(TARGET ${_exe} POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E env QT_QPA_PLATFORM=offscreen
        "${CMAKE_COMMAND}" "-DEXE=$<TARGET_FILE:${_exe}>" "-DOUT=${_list}" "-DNAME=${_exe}"
        -P "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/CuteTestDiscover.cmake"
      VERBATIM)
    set(_include "${CMAKE_CURRENT_BINARY_DIR}/${_exe}_include.cmake")
    file(WRITE "${_include}"
      "if(EXISTS [==[${_list}]==])\n"
      "  include([==[${_list}]==])\n"
      "else()\n"
      "  add_test(${_exe}_NOT_BUILT ${_exe}_NOT_BUILT)\n"
      "endif()\n")
    set_property(DIRECTORY APPEND PROPERTY TEST_INCLUDE_FILES "${_include}")

    if(NOT TARGET check)
      add_custom_target(check
        COMMAND "${CMAKE_CTEST_COMMAND}" --output-on-failure "$<$<BOOL:$<CONFIG>>:-C;$<CONFIG>>"
        WORKING_DIRECTORY "${CMAKE_BINARY_DIR}"
        COMMAND_EXPAND_LISTS USES_TERMINAL VERBATIM)
    endif()
    add_dependencies(check ${_exe})
  endforeach()
endfunction()
