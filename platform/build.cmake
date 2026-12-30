# CMake glue for the platform layer of the Tamila Editor Lab.
#
# The repository is built with Zig and Make; this file exists for hosts whose
# build system is CMake. It does not replace the Zig build: the protocol core
# stays freestanding and the publication set is produced by kati-release.
#
#   cmake -S platform -B build && cmake --build build

cmake_minimum_required(VERSION 3.20)
project(tamila_platform LANGUAGES C)

set(TAMILA_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/.." CACHE PATH "repository root")
set(KATI_ROOT "${TAMILA_ROOT}/third_party/kati" CACHE PATH "vendored protocol core")
set(TAMILA_OUT "${TAMILA_ROOT}/platform/binary/out" CACHE PATH "publication output")

option(KATI_BUILD_CORE "Build the C ABI core and its tests" ON)
option(KATI_BUILD_CLI "Build the C command line interface" ON)

if(KATI_BUILD_CORE)
  add_library(kati STATIC "${KATI_ROOT}/c/src/kati.c")
  target_include_directories(kati PUBLIC "${KATI_ROOT}/c/include")
  set_target_properties(kati PROPERTIES C_STANDARD 11 POSITION_INDEPENDENT_CODE ON)

  enable_testing()
  add_executable(kati_c_test "${KATI_ROOT}/c/tests/test.c")
  target_link_libraries(kati_c_test PRIVATE kati)
  add_test(NAME kati_c_test COMMAND kati_c_test)
endif()

if(KATI_BUILD_CLI)
  add_executable(kati_c_cli "${KATI_ROOT}/c/src/cli.c")
  target_link_libraries(kati_c_cli PRIVATE kati)
  install(TARGETS kati_c_cli RUNTIME DESTINATION bin)
endif()

install(TARGETS kati ARCHIVE DESTINATION lib)
install(FILES "${KATI_ROOT}/c/include/kati.h" DESTINATION include)
