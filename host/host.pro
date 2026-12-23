QT += core gui network quick qml testlib
CONFIG += c++17 console
CONFIG -= app_bundle
gcc|clang: QMAKE_CXXFLAGS += -Wall -Wextra -Wpedantic -Werror
TARGET = goban-host
SOURCES += main.cpp ../tests/offline.cpp ../tests/remote.cpp
HEADERS += Endpoint.h Acceptance.h QtDriver.h
macx: LIBS += -framework IOKit -framework CoreFoundation
