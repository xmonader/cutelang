# Cute CMake integration.
#
#   find_package(Cute REQUIRED)
#   cute_target_sources(<target> main.cute window.cute ...)
#
# All files of one call form one module: they see each other's declarations.
#
#   enable_testing()
#   cute_add_test(<name> TARGET <target> FILES test/window_test.cute ...
#                 [HELPERS test/fakes.cute ...] [USES <library>...])
#
# Each file of FILES becomes a Qt Test executable `<name>.<file>`, built with the
# files of HELPERS. For an executable the .cute files of the executable, without
# its `fn main`, are compiled once for all of them. For a library with a MODULE
# they link the library, and also see the private declarations of the module.
# Every `test` is a CTest test `<name>.<file>.<test>`;
# USES lists libraries with a MODULE that the test files may import besides
# those of the tested target.
# `cmake --build <dir> --target check` builds and runs all of them. Call it after
# `target_link_libraries` and `qt_add_qml_module`.
# -DCUTE_CHECKED=ON adds run-time checks for deleted objects and narrowing.

# This file is either in the source tree, as cmake/CuteConfig.cmake, or in an
# install, as <prefix>/lib/cmake/Cute/CuteConfig.cmake. `make install` writes
# share/cute/install-manifest.txt, which only an install has.
get_filename_component(_cute_prefix "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)
if(EXISTS "${_cute_prefix}/share/cute/install-manifest.txt")
  set(CUTE_RUNTIME_DIR "${_cute_prefix}/include")
  set(CUTE_BINDINGS_DIR "${_cute_prefix}/share/cute/bindings/qt6")
  set(_cute_installed_compiler "${_cute_prefix}/bin/cutec")
else()
  set(CUTE_SOURCE_DIR "${CMAKE_CURRENT_LIST_DIR}/..")
  set(CUTE_RUNTIME_DIR "${CUTE_SOURCE_DIR}/runtime")
  set(CUTE_BINDINGS_DIR "${CUTE_SOURCE_DIR}/bindings/qt6")
  set(_cute_installed_compiler "")
endif()
option(CUTE_CHECKED "Compile Cute code with run-time checks" OFF)
option(CUTE_PRECOMPILE_HEADERS "Precompile cute/runtime.h for programs of four files or more" ON)

# The installed compiler, else the release compiler of the source tree, else
# its debug build.
if(NOT CUTE_COMPILER)
  if(_cute_installed_compiler)
    set(CUTE_COMPILER "${_cute_installed_compiler}")
  elseif(EXISTS "${CUTE_SOURCE_DIR}/target/release/cutec")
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

# The QML plugin that whoever links `lib` has to link too: only a static one,
# which registers the types of a static library. The plugin of a shared library
# is a MODULE library that QML loads by itself and CMake refuses to link.
function(_cute_static_plugin out lib)
  set(${out} "" PARENT_SCOPE)
  if(TARGET ${lib}plugin)
    get_target_property(_type ${lib}plugin TYPE)
    if(_type STREQUAL "STATIC_LIBRARY")
      set(${out} ${lib}plugin PARENT_SCOPE)
    endif()
  endif()
endfunction()

# A shared library registers its QML types and files when it is loaded, and the
# linker leaves out a library that no symbol is taken from, as when only QML
# uses it. This keeps it for `target`.
function(_cute_keep_qml target scope lib)
  get_target_property(_type ${lib} TYPE)
  get_target_property(_uri ${lib} QT_QML_MODULE_URI)
  if(_type STREQUAL "SHARED_LIBRARY" AND _uri)
    target_link_options(${target} ${scope} "$<$<PLATFORM_ID:Linux>:LINKER:--no-as-needed>")
  endif()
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
    _cute_stem(_name "${_file}")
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
    _cute_static_plugin(_plugin ${_lib})
    set(_links ${_lib} ${_plugin})
    set_property(TARGET ${target} APPEND PROPERTY LINK_LIBRARIES ${_links})
    if(NOT _type STREQUAL "EXECUTABLE")
      set_property(TARGET ${target} APPEND PROPERTY INTERFACE_LINK_LIBRARIES ${_links})
      _cute_keep_qml(${target} PUBLIC ${_lib})
    else()
      _cute_keep_qml(${target} PRIVATE ${_lib})
    endif()
  endforeach()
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
