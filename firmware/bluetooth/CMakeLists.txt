cmake_minimum_required(VERSION 3.13)
set(PICO_BOARD mymuse_rp2350b_plus_w)
set(PICO_PLATFORM rp2350-arm-s)
set(PICO_HARD_FLOAT_ABI 1)
set(PICO_BOARD_HEADER_DIRS "${CMAKE_CURRENT_LIST_DIR}/../bluetooth-test/boards")
include("${PICO_SDK_PATH}/external/pico_sdk_import.cmake")
project(mymuse_bluetooth C CXX ASM)
pico_sdk_init()

find_package(Python3 REQUIRED COMPONENTS Interpreter)
set(DEMO_SOURCE "${PICO_SDK_PATH}/lib/btstack/example/a2dp_source_demo.c")
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS
    "${DEMO_SOURCE}" "${CMAKE_CURRENT_LIST_DIR}/adapt_demo.py")
execute_process(
    COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_LIST_DIR}/adapt_demo.py"
        "${DEMO_SOURCE}" "${CMAKE_CURRENT_BINARY_DIR}/mymuse_a2dp.c"
    RESULT_VARIABLE adapt_status)
if(NOT adapt_status EQUAL 0)
    message(FATAL_ERROR "Could not adapt the installed BTstack A2DP demo")
endif()

add_executable(mymuse_bluetooth bridge.c
    "${PICO_SDK_PATH}/lib/btstack/src/btstack_audio_generator.c")
target_include_directories(mymuse_bluetooth PRIVATE
    "${CMAKE_CURRENT_BINARY_DIR}"
    "${PICO_SDK_PATH}/lib/btstack/example"
    "${PICO_EXAMPLES_PATH}/bluetooth/btstack_examples/a2dp_source_demo"
    "${PICO_EXAMPLES_PATH}/bluetooth/config")
target_link_libraries(mymuse_bluetooth PRIVATE
    "${MYMUSE_RUST_LIB}" pico_stdlib pico_cyw43_arch_none pico_btstack_cyw43
    pico_btstack_ble pico_btstack_classic pico_btstack_sbc_encoder)
pico_add_linker_script_override_path(mymuse_bluetooth "${CMAKE_CURRENT_LIST_DIR}/linker")
target_compile_definitions(mymuse_bluetooth PRIVATE PICO_STACK_SIZE=16384 PICO_CORE1_STACK_SIZE=2048)
pico_enable_stdio_uart(mymuse_bluetooth 0)
pico_enable_stdio_usb(mymuse_bluetooth 1)
pico_add_extra_outputs(mymuse_bluetooth)

if(MYMUSE_DR_LIBS_PATH)
    foreach(header dr_mp3.h dr_flac.h)
        if(NOT EXISTS "${MYMUSE_DR_LIBS_PATH}/${header}")
            message(FATAL_ERROR "Missing ${header} in MYMUSE_DR_LIBS_PATH")
        endif()
    endforeach()
    target_sources(mymuse_bluetooth PRIVATE decoder.c)
    target_include_directories(mymuse_bluetooth PRIVATE "${MYMUSE_DR_LIBS_PATH}")
endif()
