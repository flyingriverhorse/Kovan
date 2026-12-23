# kovan-card.dll: Whisper on the graphics card, through Vulkan. Built on Windows by check.yml:
#   cmake -S voice/card -B built -A x64 && cmake --build built --config Release --target kovan-card
cmake_minimum_required(VERSION 3.24)
set(CMAKE_POLICY_DEFAULT_CMP0091 NEW)
set(CMAKE_MSVC_RUNTIME_LIBRARY MultiThreaded) # no library of the compiler to install
project(kovan-card C CXX)

set(GGML_VULKAN ON CACHE BOOL "" FORCE)
foreach(off BUILD_SHARED_LIBS GGML_NATIVE GGML_OPENMP WHISPER_BUILD_TESTS WHISPER_BUILD_EXAMPLES WHISPER_BUILD_SERVER)
  set(${off} OFF CACHE BOOL "" FORCE)
endforeach()

include(FetchContent)
FetchContent_Declare(whisper
  GIT_REPOSITORY https://github.com/ggml-org/whisper.cpp
  GIT_TAG 96ec4d9823e9d0211944172da35f9f29134af990) # v1.9.6
FetchContent_MakeAvailable(whisper)

add_library(kovan-card SHARED card.cpp)
target_compile_features(kovan-card PRIVATE cxx_std_17)
target_link_libraries(kovan-card PRIVATE whisper)
