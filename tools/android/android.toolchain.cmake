# Keep the NDK filename so cmake-rs recognizes the Android toolchain.
# NDK 27 needs an opt-in for 64-bit devices with 16 KiB memory pages.
set(ANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES ON)
include("$ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake")
if(NOT CMAKE_SHARED_LINKER_FLAGS MATCHES "common-page-size=16384")
    string(APPEND CMAKE_SHARED_LINKER_FLAGS " -Wl,-z,common-page-size=16384")
endif()
