# Cute CMake integration.
#
#   find_package(Cute REQUIRED)
#   cute_target_sources(<target> main.cute window.cute ...)
#
# All files of one call form one module: they see each other's declarations.
#
#   enable_testing()
#   cute_add_test(<name> TARGET <target> FILES test/window_test.cute ...)
#
# Each file of FILES becomes a Qt Test executable `<name>.<file>`. For an
# executable it is built with the .cute files of the executable but without its
# `fn main`. For a library with a MODULE it links the library, and also sees the
# private declarations of the module. Every `test` in it is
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

# The arguments every run of cutec gets, and the files whose change reruns it.
function(_cute_flags out_flags out_depends)
  set(_flags --bindings "${CUTE_BINDINGS_DIR}")
  if(CUTE_CHECKED)
    list(APPEND _flags --checked)
  endif()
  file(GLOB _bindings CONFIGURE_DEPENDS "${CUTE_BINDINGS_DIR}/*.qapi")
  set(${out_flags} ${_flags} PARENT_SCOPE)
  set(${out_depends} ${_bindings} "${CUTE_COMPILER}" PARENT_SCOPE)
endfunction()

# What a manifest says about the modules `ARGN`, and what reading them needs.
function(_cute_uses caller target out_lines out_depends)
  set(_lines "")
  set(_depends)
  foreach(_lib IN LISTS ARGN)
    if(NOT TARGET ${_lib})
      message(FATAL_ERROR "${caller}(${target} USES ${_lib}): there is no target `${_lib}`; define it first")
    endif()
    get_target_property(_module ${_lib} CUTE_MODULE)
    if(NOT _module)
      message(FATAL_ERROR
        "${caller}(${target} USES ${_lib}): `${_lib}` has no MODULE; "
        "call cute_target_sources(${_lib} MODULE <Name> ...) before this")
    endif()
    get_target_property(_manifest ${_lib} CUTE_MANIFEST)
    get_target_property(_needs ${_lib} CUTE_DEPENDS)
    string(APPEND _lines "uses ${_manifest}\n")
    list(APPEND _depends ${_needs})
  endforeach()
  list(REMOVE_DUPLICATES _depends)
  set(${out_lines} "${_lines}" PARENT_SCOPE)
  set(${out_depends} ${_depends} PARENT_SCOPE)
endfunction()

# Writes a manifest and lists it in cute_modules.txt, where the language server
# looks. A file is only rewritten when it changes, so that configuring rebuilds
# nothing.
function(_cute_manifest path content)
  file(CONFIGURE OUTPUT "${path}" CONTENT "${content}" @ONLY)
  set_property(GLOBAL APPEND PROPERTY CUTE_MANIFESTS "${path}")
  get_property(_all GLOBAL PROPERTY CUTE_MANIFESTS)
  list(JOIN _all "\n" _all)
  file(CONFIGURE OUTPUT "${CMAKE_BINARY_DIR}/cute_modules.txt" CONTENT "${_all}\n" @ONLY)
endfunction()

#   cute_target_sources(<target> [MODULE <Name>] <file.cute>... [USES <library>...])
#
# MODULE names the module of a library, which is its C++ namespace. USES lists
# libraries whose modules the files may `import`, and links them.
function(cute_target_sources target)
  cmake_parse_arguments(PARSE_ARGV 1 _arg "" "MODULE" "USES")
  set(_files ${_arg_UNPARSED_ARGUMENTS})
  # Files written after USES are still files.
  set(_late ${_arg_USES})
  list(FILTER _late INCLUDE REGEX "\\.cute$")
  list(FILTER _arg_USES EXCLUDE REGEX "\\.cute$")
  list(APPEND _files ${_late})

  set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${target}")
  file(MAKE_DIRECTORY "${_gen_dir}")
  set(_prefix "")
  get_target_property(_type ${target} TYPE)
  if(_arg_MODULE)
    get_property(_taken GLOBAL PROPERTY CUTE_MODULE_NAMES)
    if(_arg_MODULE IN_LIST _taken)
      message(FATAL_ERROR "cute_target_sources(${target}): there is already a module `${_arg_MODULE}`")
    endif()
    if(_type STREQUAL "EXECUTABLE")
      message(FATAL_ERROR "cute_target_sources(${target}): MODULE is for libraries, not executables")
    endif()
    if(_type STREQUAL "SHARED_LIBRARY" AND WIN32)
      message(FATAL_ERROR "cute_target_sources(${target}): shared Cute modules are not supported on Windows")
    endif()
    set_property(GLOBAL APPEND PROPERTY CUTE_MODULE_NAMES ${_arg_MODULE})
    set(_prefix "${_arg_MODULE}.")
  endif()

  set(_sources)
  set(_generated)
  foreach(_file IN LISTS _files)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_name "${_file}" NAME_WLE)
    list(APPEND _sources "${_abs}")
    list(APPEND _generated "${_gen_dir}/${_prefix}${_name}.cute.h" "${_gen_dir}/${_prefix}${_name}.cute.cpp")
    if(_arg_MODULE)
      list(APPEND _generated "${_gen_dir}/${_prefix}${_name}.cute.tpl.h")
    endif()
  endforeach()
  _cute_flags(_flags _tools)
  set_property(TARGET ${target} APPEND PROPERTY CUTE_SOURCES ${_sources})

  if(NOT _arg_MODULE AND NOT _arg_USES)
    set(_input ${_sources})
    set(_depends ${_sources})
  else()
    _cute_uses(cute_target_sources ${target} _lines _needs ${_arg_USES})
    set(_content "")
    if(_arg_MODULE)
      string(APPEND _content "module ${_arg_MODULE}\n")
      list(APPEND _generated "${_gen_dir}/${_arg_MODULE}.export.h")
    endif()
    foreach(_source IN LISTS _sources)
      string(APPEND _content "source ${_source}\n")
    endforeach()
    string(APPEND _content "${_lines}")
    set(_manifest "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${target}.manifest")
    _cute_manifest("${_manifest}" "${_content}")
    set(_input --manifest "${_manifest}")
    set(_depends "${_manifest}" ${_sources} ${_needs})
    set_target_properties(${target} PROPERTIES
      CUTE_MANIFEST "${_manifest}"
      CUTE_DEPENDS "${_depends}"
      CUTE_USES "${_arg_USES}")
  endif()
  add_custom_command(
    OUTPUT ${_generated}
    COMMAND "${CUTE_COMPILER}" compile ${_input} --out-dir "${_gen_dir}" ${_flags}
    DEPENDS ${_depends} ${_tools}
    COMMENT "cutec: ${target}"
    VERBATIM)

  target_sources(${target} PRIVATE ${_generated})
  target_compile_features(${target} PUBLIC cxx_std_20)
  # `Int` arithmetic wraps around instead of being undefined.
  target_compile_options(${target} PRIVATE $<$<CXX_COMPILER_ID:GNU,Clang,AppleClang>:-fwrapv>)
  if(_arg_MODULE)
    set_target_properties(${target} PROPERTIES CUTE_MODULE "${_arg_MODULE}")
    target_include_directories(${target} PUBLIC "${_gen_dir}" "${CUTE_RUNTIME_DIR}")
    if(_type STREQUAL "SHARED_LIBRARY")
      target_compile_definitions(${target} PRIVATE CUTE_BUILD_${_arg_MODULE})
      # Only what cutec marks is exported.
      set_target_properties(${target} PROPERTIES CXX_VISIBILITY_PRESET hidden VISIBILITY_INLINES_HIDDEN ON)
    else()
      target_compile_definitions(${target} PUBLIC CUTE_STATIC_${_arg_MODULE})
    endif()
  else()
    target_include_directories(${target} PRIVATE "${_gen_dir}" "${CUTE_RUNTIME_DIR}")
  endif()
  # The properties and not `target_link_libraries`, which the caller may use
  # without PUBLIC or PRIVATE.
  foreach(_lib IN LISTS _arg_USES)
    set(_links ${_lib})
    if(TARGET ${_lib}plugin)
      list(APPEND _links ${_lib}plugin)
    endif()
    set_property(TARGET ${target} APPEND PROPERTY LINK_LIBRARIES ${_links})
    if(NOT _type STREQUAL "EXECUTABLE")
      set_property(TARGET ${target} APPEND PROPERTY INTERFACE_LINK_LIBRARIES ${_links})
    endif()
  endforeach()
endfunction()

function(cute_add_test name)
  cmake_parse_arguments(PARSE_ARGV 1 _arg "" "TARGET" "FILES")
  if(NOT _arg_TARGET OR NOT _arg_FILES OR _arg_UNPARSED_ARGUMENTS)
    message(FATAL_ERROR "usage: cute_add_test(<name> TARGET <target> FILES <test.cute>...)")
  endif()
  if(NOT TARGET ${_arg_TARGET})
    message(FATAL_ERROR "cute_add_test: there is no target `${_arg_TARGET}`")
  endif()
  get_target_property(_type ${_arg_TARGET} TYPE)
  get_target_property(_module ${_arg_TARGET} CUTE_MODULE)
  if(NOT _type STREQUAL "EXECUTABLE" AND NOT _module)
    message(FATAL_ERROR "cute_add_test: the library `${_arg_TARGET}` needs a MODULE to be tested")
  endif()
  get_target_property(_uses ${_arg_TARGET} CUTE_USES)
  if(NOT _uses)
    set(_uses)
  endif()
  get_target_property(_app ${_arg_TARGET} CUTE_SOURCES)
  if(NOT _app)
    message(FATAL_ERROR "cute_add_test: call cute_target_sources(${_arg_TARGET} ...) first")
  endif()
  if(NOT CMAKE_TESTING_ENABLED)
    message(FATAL_ERROR "cute_add_test: call enable_testing() in the top CMakeLists.txt first")
  endif()

  find_package(Qt6 REQUIRED COMPONENTS Test)
  _cute_flags(_flags _tools)
  _cute_uses(cute_add_test ${_arg_TARGET} _lines _needs ${_uses})

  foreach(_file IN LISTS _arg_FILES)
    get_filename_component(_abs "${_file}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(_stem "${_file}" NAME_WLE)
    set(_exe "${name}.${_stem}")
    set(_gen_dir "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_exe}")
    file(MAKE_DIRECTORY "${_gen_dir}")
    set(_generated)
    # A library is linked; only the test is generated.
    set(_compiled ${_app} "${_abs}")
    if(_module)
      set(_compiled "${_abs}")
    endif()
    foreach(_source IN LISTS _compiled)
      get_filename_component(_name "${_source}" NAME_WLE)
      list(APPEND _generated "${_gen_dir}/${_name}.cute.h" "${_gen_dir}/${_name}.cute.cpp")
    endforeach()
    set(_manifest)
    if(NOT _module AND NOT _uses)
      set(_input ${_app} --test "${_abs}")
    else()
      set(_content "")
      if(_module)
        string(APPEND _content "module ${_module}\n")
      endif()
      foreach(_source IN LISTS _app)
        string(APPEND _content "source ${_source}\n")
      endforeach()
      string(APPEND _content "${_lines}test ${_abs}\n")
      set(_manifest "${CMAKE_CURRENT_BINARY_DIR}/cute_gen/${_exe}.manifest")
      _cute_manifest("${_manifest}" "${_content}")
      set(_input --manifest "${_manifest}")
    endif()
    add_custom_command(
      OUTPUT ${_generated}
      COMMAND "${CUTE_COMPILER}" compile ${_input} --out-dir "${_gen_dir}" ${_flags}
      DEPENDS ${_manifest} ${_app} "${_abs}" ${_needs} ${_tools}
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
    if(_module)
      target_link_libraries(${_exe} PRIVATE ${_arg_TARGET})
    endif()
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
