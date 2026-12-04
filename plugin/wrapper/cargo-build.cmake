# Runs at build time: compile the Rust plugin as a static library and record the
# system libraries it needs in a linker response file.
#
# Inputs: CARGO, MANIFEST, TARGET_DIR, PROFILE (release|debug), RSP, TOUCH_FILE

set(args rustc --manifest-path "${MANIFEST}" --target-dir "${TARGET_DIR}"
    --lib --crate-type staticlib --no-default-features --ignore-rust-version)
if (PROFILE STREQUAL "release")
    list(APPEND args --release)
endif()
list(APPEND args -- --print native-static-libs)

function(run_cargo out)
    execute_process(COMMAND "${CARGO}" ${args}
        RESULT_VARIABLE rc ERROR_VARIABLE err OUTPUT_VARIABLE so)
    message("${err}")
    if (NOT rc EQUAL 0)
        message(FATAL_ERROR "cargo failed (${rc})")
    endif()
    set(${out} "${err}" PARENT_SCOPE)
endfunction()

run_cargo(log)
string(REGEX MATCH "native-static-libs: ([^\n]*)" found "${log}")
if (NOT found AND NOT EXISTS "${RSP}")
    # cargo was already up to date, so rustc printed nothing: rebuild the last
    # crate only (touching its root) to get the list
    file(TOUCH "${TOUCH_FILE}")
    run_cargo(log)
    string(REGEX MATCH "native-static-libs: ([^\n]*)" found "${log}")
endif()
if (found)
    set(libs "${CMAKE_MATCH_1}")
    if (WIN32)
        # rustc prints `kernel32.lib ...` for MSVC; the response file takes them as-is
        file(WRITE "${RSP}" "${libs}\n")
    else()
        file(WRITE "${RSP}" "${libs}\n")
    endif()
endif()
if (NOT EXISTS "${RSP}")
    message(FATAL_ERROR "couldn't get the native library list from rustc")
endif()
