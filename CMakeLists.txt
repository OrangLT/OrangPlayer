cmake_minimum_required(VERSION 3.21)
project(orangplayer VERSION 1.2.6 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

find_package(Qt6 6.5 REQUIRED COMPONENTS Quick QuickControls2 OpenGL Network Sql Svg Concurrent WebSockets)
find_package(PkgConfig REQUIRED)
pkg_check_modules(MPV REQUIRED IMPORTED_TARGET mpv)
pkg_check_modules(TAGLIB REQUIRED IMPORTED_TARGET taglib)
if(NOT WIN32)
    find_package(Qt6 REQUIRED COMPONENTS DBus)
    pkg_check_modules(PULSE REQUIRED IMPORTED_TARGET libpulse)
endif()
qt_standard_project_setup(REQUIRES 6.5)

qt_add_executable(orangplayer src/main.cpp)

file(GLOB QML_FILES RELATIVE ${CMAKE_CURRENT_SOURCE_DIR} qml/*.qml)
file(GLOB ICONS RELATIVE ${CMAKE_CURRENT_SOURCE_DIR} assets/icons/*.svg)
set_source_files_properties(qml/Theme.qml qml/Ui.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
# flat module root so every qml file sees the c++ types
foreach(f ${QML_FILES})
    get_filename_component(n ${f} NAME)
    set_source_files_properties(${f} PROPERTIES QT_RESOURCE_ALIAS ${n})
endforeach()

qt_add_qml_module(orangplayer
    URI Orang
    QML_FILES ${QML_FILES}
    SOURCES
        src/Player.h src/Player.cpp
        src/VideoItem.h src/VideoItem.cpp
        src/Tracks.h src/Tracks.cpp
        src/Library.h src/Library.cpp
        src/Lyrics.h src/Lyrics.cpp
        src/Search.h src/Search.cpp
        src/Spotify.h src/Spotify.cpp
        src/YouTube.h src/YouTube.cpp
        src/Downloads.h src/Downloads.cpp
        src/Skins.h src/Skins.cpp
        src/Discord.h src/Discord.cpp
        src/Visualizer.h src/Visualizer.cpp src/Spectrum.h
        src/Together.h src/Together.cpp
        src/Snow.h src/Snow.cpp
    RESOURCES
        assets/logo.svg assets/fonts/Inter.ttf ${ICONS}
)
# AOT C++ uses Qt private API, which breaks the AUR binary on Qt updates
option(ORANG_BYTECODE_QML "compile QML to bytecode only" OFF)
if(ORANG_BYTECODE_QML)
    set_target_properties(orangplayer PROPERTIES QT_QMLCACHEGEN_ARGUMENTS "--only-bytecode")
endif()

target_include_directories(orangplayer PRIVATE src)
target_compile_definitions(orangplayer PRIVATE ORANGPLAYER_VERSION="${PROJECT_VERSION}")
target_link_libraries(orangplayer PRIVATE
    Qt6::Quick Qt6::QuickControls2 Qt6::OpenGL Qt6::Network Qt6::Sql Qt6::Svg Qt6::Concurrent Qt6::WebSockets
    PkgConfig::MPV PkgConfig::TAGLIB)
if(WIN32)
    set_target_properties(orangplayer PROPERTIES WIN32_EXECUTABLE ON)
    target_sources(orangplayer PRIVATE packaging/windows/orangplayer.rc)
    target_link_libraries(orangplayer PRIVATE ole32)
else()
    target_sources(orangplayer PRIVATE src/Mpris.h src/Mpris.cpp)
    target_link_libraries(orangplayer PRIVATE Qt6::DBus PkgConfig::PULSE)
endif()

include(GNUInstallDirs)
if(WIN32)
    # packaging/windows/build.sh adds qt, mpv and the tools
    install(TARGETS orangplayer RUNTIME DESTINATION .)
    install(DIRECTORY skins/ DESTINATION skins)
    return()
endif()
install(TARGETS orangplayer RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
install(DIRECTORY skins/ DESTINATION ${CMAKE_INSTALL_DATADIR}/orangplayer/skins)
install(FILES packaging/orangplayer.desktop DESTINATION ${CMAKE_INSTALL_DATADIR}/applications)
install(FILES assets/logo.svg DESTINATION ${CMAKE_INSTALL_DATADIR}/icons/hicolor/scalable/apps RENAME orangplayer.svg)
if(EXISTS ${CMAKE_SOURCE_DIR}/spotify/target/release/orang-spotify)
    install(PROGRAMS spotify/target/release/orang-spotify DESTINATION ${CMAKE_INSTALL_LIBDIR}/orangplayer)
endif()
install(PROGRAMS tools/orang-ytmusic DESTINATION ${CMAKE_INSTALL_LIBDIR}/orangplayer)
