cmake_minimum_required(VERSION 3.20)
project(aurellia_viewer VERSION 0.1.0 LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

option(AURELLIA_VIEWER_WITH_RAYLIB "Build interactive raylib viewer when raylib is available" OFF)

add_executable(aurellia-viewer
    src/main.cpp
    src/cli.cpp
    src/ffmpeg_encoder.cpp
    src/glb_inspector.cpp
)
target_include_directories(aurellia-viewer PRIVATE include)
target_compile_features(aurellia-viewer PRIVATE cxx_std_20)

if (UNIX)
  target_compile_definitions(aurellia-viewer PRIVATE AURELLIA_VIEWER_POSIX=1)
endif()

if(AURELLIA_VIEWER_WITH_RAYLIB)
  find_package(raylib CONFIG REQUIRED)
  target_sources(aurellia-viewer PRIVATE src/raylib_viewer.cpp)
  target_link_libraries(aurellia-viewer PRIVATE raylib)
  target_compile_definitions(aurellia-viewer PRIVATE AURELLIA_VIEWER_RAYLIB=1)
endif()

install(TARGETS aurellia-viewer RUNTIME DESTINATION bin)
