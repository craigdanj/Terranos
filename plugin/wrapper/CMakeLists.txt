# Terranos as CLAP, VST3 and AUv2 (macOS), using clap-wrapper's "clap-first" build.
#
#   cmake -S plugin/wrapper -B target/wrapper -DCMAKE_BUILD_TYPE=Release
#   cmake --build target/wrapper --config Release
#
# or just run plugin/build-formats.sh, which also installs them. The Rust plugin (plugin/) is compiled as
# a static library and linked into each format; clap-wrapper translates the
# CLAP plugin into VST3 and Audio Unit for hosts that don't load CLAP.

cmake_minimum_required(VERSION 3.21)
set(CMAKE_OSX_DEPLOYMENT_TARGET "11.0" CACHE STRING "Minimum macOS version")
project(terranos-formats VERSION 0.2.0 LANGUAGES C CXX)
if (APPLE)
    enable_language(OBJC OBJCXX)
endif()

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

set(TERRANOS_FORMATS "CLAP;VST3;AUV2" CACHE STRING "Formats to build (CLAP VST3 AUV2)")
set(CLAP_WRAPPER_TAG "v0.18.0" CACHE STRING "clap-wrapper release to use")

# --- clap-wrapper (it fetches the CLAP, VST3 and AudioUnit SDKs it needs)
set(CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES TRUE CACHE BOOL "Let clap-wrapper fetch the CLAP, VST3 and AudioUnit SDKs")
include(FetchContent)
FetchContent_Declare(clap-wrapper
    GIT_REPOSITORY https://github.com/free-audio/clap-wrapper.git
    GIT_TAG ${CLAP_WRAPPER_TAG}
    GIT_SHALLOW TRUE)
FetchContent_MakeAvailable(clap-wrapper)

# --- the Rust plugin as a static library
set(TERRANOS_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../..")
find_program(CARGO cargo HINTS "$ENV{HOME}/.cargo/bin" REQUIRED)
if (CMAKE_BUILD_TYPE STREQUAL "Debug")
    set(RUST_PROFILE debug)
else()
    set(RUST_PROFILE release)
endif()
# share the workspace target dir: only the plugin crate rebuilds for the static lib
set(RUST_TARGET_DIR "${TERRANOS_ROOT}/target")
if (WIN32)
    set(RUST_LIB "${RUST_TARGET_DIR}/${RUST_PROFILE}/terranos_clap.lib")
else()
    set(RUST_LIB "${RUST_TARGET_DIR}/${RUST_PROFILE}/libterranos_clap.a")
endif()
set(RUST_RSP "${CMAKE_BINARY_DIR}/rust-native-libs.rsp")

file(GLOB_RECURSE RUST_SOURCES CONFIGURE_DEPENDS
    "${TERRANOS_ROOT}/src/*.rs" "${TERRANOS_ROOT}/plugin/src/*.rs")
add_custom_command(
    OUTPUT "${RUST_LIB}" "${RUST_RSP}"
    COMMAND "${CMAKE_COMMAND}"
        -DCARGO=${CARGO}
        -DMANIFEST=${TERRANOS_ROOT}/plugin/Cargo.toml
        -DTARGET_DIR=${RUST_TARGET_DIR}
        -DPROFILE=${RUST_PROFILE}
        -DRSP=${RUST_RSP}
        -DTOUCH_FILE=${TERRANOS_ROOT}/plugin/src/lib.rs
        -P "${CMAKE_CURRENT_SOURCE_DIR}/cargo-build.cmake"
    DEPENDS ${RUST_SOURCES} "${TERRANOS_ROOT}/Cargo.toml" "${TERRANOS_ROOT}/plugin/Cargo.toml"
    WORKING_DIRECTORY "${TERRANOS_ROOT}"
    COMMENT "Building the Terranos Rust plugin (static library)"
    USES_TERMINAL VERBATIM)
add_custom_target(terranos-rust DEPENDS "${RUST_LIB}" "${RUST_RSP}")

add_library(terranos-impl INTERFACE)
add_dependencies(terranos-impl terranos-rust)
target_link_libraries(terranos-impl INTERFACE "${RUST_LIB}" clap)
# system libraries the Rust code needs, as reported by rustc
target_link_options(terranos-impl INTERFACE "@${RUST_RSP}")
if (APPLE)
    # baseview/egui on macOS (rustc lists some, these cover the rest)
    target_link_libraries(terranos-impl INTERFACE
        "-framework AppKit" "-framework CoreFoundation" "-framework CoreGraphics"
        "-framework CoreAudio" "-framework AudioToolbox" "-framework CoreMIDI"
        "-framework OpenGL" "-framework QuartzCore" "-framework Foundation"
        "-framework UniformTypeIdentifiers" objc)
endif()

make_clapfirst_plugins(
    TARGET_NAME terranos
    IMPL_TARGET terranos-impl
    OUTPUT_NAME "Terranos"
    ENTRY_SOURCE "${CMAKE_CURRENT_SOURCE_DIR}/entry.cpp"
    BUNDLE_IDENTIFIER "audio.terranos.synth"
    BUNDLE_VERSION ${PROJECT_VERSION}
    # build-formats.sh installs the bundles (clap-wrapper's copy step writes to a literal "~")
    COPY_AFTER_BUILD FALSE
    PLUGIN_FORMATS ${TERRANOS_FORMATS}
    ASSET_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/plugins"

    AUV2_MANUFACTURER_NAME "Terranos"
    AUV2_MANUFACTURER_CODE "Trrn"
    AUV2_SUBTYPE_CODE "Trns"
    AUV2_INSTRUMENT_TYPE "aumu"
)
