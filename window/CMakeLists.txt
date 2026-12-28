cmake_minimum_required(VERSION 3.21)
project(traytya-window LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

find_package(Qt6 6.4 REQUIRED COMPONENTS Widgets Network Svg)
# Lets the tray panel sit beside the tray on Wayland desktops that support it. Works without.
find_package(LayerShellQt QUIET)

# Everything but main.cpp, compiled once for the program and for its tests.
add_library(parts OBJECT src/engine.cpp src/servers.cpp src/bits.cpp src/dialogs.cpp src/logpane.cpp src/table.cpp
  src/mainwindow.cpp src/panel.cpp src/platform.cpp)
target_include_directories(parts PUBLIC src)
target_link_libraries(parts PUBLIC Qt6::Widgets Qt6::Network Qt6::Svg)
target_precompile_headers(parts PRIVATE <QtWidgets>)
if(NOT MSVC)
  target_compile_options(parts PUBLIC -Wall -Wextra)
endif()
if(LayerShellQt_FOUND)
  target_link_libraries(parts PUBLIC LayerShellQt::Interface)
  target_compile_definitions(parts PRIVATE HAVE_LAYER_SHELL)
endif()

qt_add_executable(traytya-window src/main.cpp)
target_link_libraries(traytya-window PRIVATE parts)
qt_add_resources(traytya-window assets PREFIX / BASE ../assets FILES
  ../assets/traytya.svg ../assets/traytya-256.png
  ../assets/tray/dark-on.svg ../assets/tray/dark-off.svg ../assets/tray/light-on.svg ../assets/tray/light-off.svg)

option(TRAYTYA_TESTS "Build the window's tests" OFF)
if(TRAYTYA_TESTS)
  enable_testing()
  find_package(Qt6 REQUIRED COMPONENTS Test)
  qt_add_executable(window-test tests/window_test.cpp)
  target_link_libraries(window-test PRIVATE parts Qt6::Test)
  target_compile_definitions(window-test PRIVATE FAKE_ENGINE="${CMAKE_CURRENT_SOURCE_DIR}/tests/fake-engine.sh")
  add_test(NAME window COMMAND window-test)
  set_tests_properties(window PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen")
endif()

install(TARGETS traytya-window RUNTIME DESTINATION bin)
