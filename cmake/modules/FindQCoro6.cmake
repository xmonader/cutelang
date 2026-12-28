# Finds QCoro for `async fn`. An installed QCoro 6 is used when there is one;
# otherwise the pinned release is downloaded and built with the project.
# FETCHCONTENT_SOURCE_DIR_QCORO=<dir> uses a local checkout instead.
find_package(QCoro6 CONFIG QUIET COMPONENTS ${QCoro6_FIND_COMPONENTS})

if(NOT QCoro6_FOUND AND NOT TARGET QCoro::Core)
  include(FetchContent)
  set(QCORO_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
  set(QCORO_BUILD_TESTING OFF CACHE BOOL "" FORCE)
  foreach(_part QTDBUS QTWEBSOCKETS QTQUICK QML QTTEST)
    set(QCORO_WITH_${_part} OFF CACHE BOOL "" FORCE)
  endforeach()
  if("Network" IN_LIST QCoro6_FIND_COMPONENTS)
    set(QCORO_WITH_QTNETWORK ON CACHE BOOL "" FORCE)
  else()
    set(QCORO_WITH_QTNETWORK OFF CACHE BOOL "" FORCE)
  endif()
  set(USE_QT_VERSION 6 CACHE STRING "" FORCE)
  set(_qcoro_options)
  if(CMAKE_VERSION VERSION_GREATER_EQUAL 3.28)
    set(_qcoro_options EXCLUDE_FROM_ALL SYSTEM)
  endif()
  # v0.13.0, by commit so that a moved tag cannot change what is built.
  FetchContent_Declare(qcoro
    GIT_REPOSITORY https://github.com/qcoro/qcoro.git
    GIT_TAG 98f23d8d8d67e9e24217d268927faec97c713fb0
    ${_qcoro_options})
  FetchContent_MakeAvailable(qcoro)
  # In a source build the targets are called QCoro6Core and so on. The
  # project's warning flags are not meant for QCoro's own sources.
  foreach(_part Core Network)
    if(TARGET QCoro6${_part})
      target_compile_options(QCoro6${_part} PRIVATE -w)
      # A shared library of the project may link it.
      set_target_properties(QCoro6${_part} PROPERTIES POSITION_INDEPENDENT_CODE ON)
      if(NOT TARGET QCoro::${_part})
        add_library(QCoro::${_part} ALIAS QCoro6${_part})
      endif()
    endif()
  endforeach()
endif()

if(TARGET QCoro::Core)
  set(QCoro6_FOUND TRUE)
endif()
