cmake_minimum_required(VERSION 3.16)
project(li_lang VERSION 0.1.0 LANGUAGES CXX)

# 宿主语言固定为 C++20；不依赖任何第三方库。
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
    set(CMAKE_BUILD_TYPE Release CACHE STRING "构建类型" FORCE)
endif()

set(LI_SOURCES
    src/main.cpp
    src/lexer.cpp
    src/parser.cpp
    src/sema.cpp
    src/codegen.cpp
    src/program.cpp
    src/runtime.cpp
    src/cache.cpp
    src/modules.cpp
)

add_executable(li_cli ${LI_SOURCES})
set_target_properties(li_cli PROPERTIES OUTPUT_NAME "李")

target_include_directories(li_cli PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)

# 关闭异常与 RTTI：运行时不抛出 C++ 异常，错误通过诊断与结果值传递。
if(MSVC)
    target_compile_options(li_cli PRIVATE /W4 /EHs-c- /GR- /utf-8)
else()
    target_compile_options(li_cli PRIVATE -Wall -Wextra -fno-exceptions -fno-rtti)
endif()

# 允许发行构建注入额外链接/编译参数（例如交叉编译静态链接）
if(DEFINED LI_EXTRA_CXX_FLAGS AND NOT "${LI_EXTRA_CXX_FLAGS}" STREQUAL "")
    separate_arguments(LI_EXTRA_FLAGS_LIST UNIX_COMMAND "${LI_EXTRA_CXX_FLAGS}")
    target_compile_options(li_cli PRIVATE ${LI_EXTRA_FLAGS_LIST})
    target_link_options(li_cli PRIVATE ${LI_EXTRA_FLAGS_LIST})
endif()

install(TARGETS li_cli RUNTIME DESTINATION bin)

enable_testing()
find_package(Python3 COMPONENTS Interpreter)
if(Python3_Interpreter_FOUND)
    add_test(
        NAME li_language_tests
        COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/tests/运行测试.py
                --binary $<TARGET_FILE:li_cli>
        WORKING_DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}
    )
endif()
