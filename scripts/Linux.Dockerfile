FROM rust:1.100.0-bookworm AS emulator

RUN apt-get update && apt-get install -y --no-install-recommends \
    qt6-base-dev qt6-declarative-dev libqt6svg6 fonts-dejavu-core \
    qml6-module-qtqml-workerscript qml6-module-qtquick qml6-module-qtquick-window \
    qml6-module-qtquick-controls qml6-module-qtquick-templates qml6-module-qtquick-layouts \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /appload
COPY appload/ .
# Bookworm's Qt 6.4 lacks this newer QQuickItem API. QTFB is external-app only.
# Also use indexed access to QQmlListProperty; for...of needs newer Qt.
RUN sed -i 's/setFocusPolicy(Qt::StrongFocus);//' src/qtfb/FBController.h && \
    sed -i 's/for(let i of library.applications) {/const apps = library.applications; for (let n=0; n<apps.length; ++n) { const i = apps[n];/' resources/qml/appload.qml && \
    qmake6 . && make -j4 && \
    mkdir applications_root testing_extensions && \
    sed -i '/id: window/a\    Smoke { view: loader.item }' _start.qml
COPY linux-smoke.qml Smoke.qml
ENV QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
ENTRYPOINT ["timeout", "10s", "./appload"]

FROM emulator AS example
RUN cd examples/appload/full && \
    cargo build --locked --manifest-path backend/Cargo.toml && \
    mkdir -p output/backend && cp manifest.json icon.png output/ && \
    "$(qmake6 -query QT_HOST_LIBEXECS)/rcc" -binary application.qrc -o output/resources.rcc && \
    cp backend/target/debug/backend output/backend/entry && \
    mv output /appload/applications_root/example

FROM emulator AS goban
COPY project/ /project/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/project/target \
    cd /project && cargo build --locked -p goban-app --bin goban && \
    install -D target/debug/goban /appload/applications_root/goban/backend/entry
COPY ui/ /ui/
RUN cd /ui && app=/appload/applications_root/goban && \
    cp manifest.json icon.png "$app/" && \
    "$(qmake6 -query QT_HOST_LIBEXECS)/rcc" -binary resources.qrc -o "$app/resources.rcc"
ENV GOBAN_MODE=dev
