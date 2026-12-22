cmake_minimum_required(VERSION 3.18.2)
project(rapfi_ios_bridge LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

if(NOT DEFINED RAPFI_SRC_DIR)
    set(RAPFI_SRC_DIR "${CMAKE_CURRENT_SOURCE_DIR}/vendor/rapfi/Rapfi")
endif()

add_subdirectory("${RAPFI_SRC_DIR}/external/cpptoml" "${CMAKE_CURRENT_BINARY_DIR}/cpptoml" EXCLUDE_FROM_ALL)
add_subdirectory("${RAPFI_SRC_DIR}/external/lz4" "${CMAKE_CURRENT_BINARY_DIR}/lz4" EXCLUDE_FROM_ALL)
add_subdirectory("${RAPFI_SRC_DIR}/external/simde" "${CMAKE_CURRENT_BINARY_DIR}/simde" EXCLUDE_FROM_ALL)
add_subdirectory("${RAPFI_SRC_DIR}/external/flat.hpp" "${CMAKE_CURRENT_BINARY_DIR}/flat" EXCLUDE_FROM_ALL)
add_subdirectory("${RAPFI_SRC_DIR}/external/zip" "${CMAKE_CURRENT_BINARY_DIR}/zip" EXCLUDE_FROM_ALL)

file(GLOB_RECURSE RAPFI_CORE_SOURCES
    "${RAPFI_SRC_DIR}/core/*.cpp"
    "${RAPFI_SRC_DIR}/eval/*.cpp"
    "${RAPFI_SRC_DIR}/game/*.cpp"
    "${RAPFI_SRC_DIR}/search/*.cpp"
    "${RAPFI_SRC_DIR}/database/*.cpp"
    "${RAPFI_SRC_DIR}/config.cpp"
    "${RAPFI_SRC_DIR}/command/command.cpp"
)
list(FILTER RAPFI_CORE_SOURCES EXCLUDE REGEX "onnxevaluator\\.cpp$")

add_library(rapfi_ios_bridge STATIC
    ${RAPFI_CORE_SOURCES}
    "${CMAKE_CURRENT_SOURCE_DIR}/rapfi_ios_bridge.cpp"
)

target_include_directories(rapfi_ios_bridge PUBLIC
    "${CMAKE_CURRENT_SOURCE_DIR}"
    "${RAPFI_SRC_DIR}"
    "${RAPFI_SRC_DIR}/external"
)

target_compile_definitions(rapfi_ios_bridge PRIVATE
    MULTI_THREADING
)

if(IOS OR (APPLE AND CMAKE_SYSTEM_PROCESSOR MATCHES "arm64|aarch64"))
    target_compile_definitions(rapfi_ios_bridge PRIVATE USE_NEON USE_NEON_DOTPROD)
    target_compile_options(rapfi_ios_bridge PRIVATE -O3 -march=armv8.2-a+dotprod)
elseif(CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64|AMD64")
    target_compile_definitions(rapfi_ios_bridge PRIVATE USE_SSE USE_AVX2 USE_BMI2)
    target_compile_options(rapfi_ios_bridge PRIVATE -O3 -mavx2 -mbmi2 -mfma -msse4.1)
else()
    target_compile_options(rapfi_ios_bridge PRIVATE -O3)
endif()

target_link_libraries(rapfi_ios_bridge PUBLIC cpptoml lz4 simde flat.hpp zip)
find_package(Threads REQUIRED)
target_link_libraries(rapfi_ios_bridge PUBLIC Threads::Threads)

option(BUILD_BRIDGE_TEST "Build standalone bridge verification test" OFF)
if(BUILD_BRIDGE_TEST)
    add_executable(test_rapfi_bridge "${CMAKE_CURRENT_SOURCE_DIR}/test_bridge.cpp")
    target_link_libraries(test_rapfi_bridge PRIVATE rapfi_ios_bridge)
endif()
