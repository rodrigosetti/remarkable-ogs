QT += core gui network quick qml testlib
CONFIG += c++17 console
CONFIG -= app_bundle
TARGET = goban-host
SOURCES += main.cpp ../tests/offline.cpp
HEADERS += Endpoint.h Acceptance.h
macx: LIBS += -framework IOKit -framework CoreFoundation
