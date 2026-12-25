idf_component_register(SRCS "main.c" "screen.c" "pc_screen.c" "pc_audio.c" "usb_hid.c" "usb_link.c" "usb_audio.c" "xinput.c" "fish.c" "guide.c" "ota.c" "app_mode.c" "dither_pie.S"
                       INCLUDE_DIRS "."
                       PRIV_REQUIRES app_update esp_app_format bootloader_support esp_partition esp_wifi esp_netif esp_eth esp_event nvs_flash esp_http_server esp_timer lwip esp_lcd esp_driver_ledc esp_driver_i2c esp_psram esp_driver_jpeg esp_driver_dma esp_driver_i2s esp_driver_gpio esp_hw_support espressif__tinyusb)

# idf.py -D SHARE_BUILD=1：不帶 Wi-Fi 帳密的更新檔，可以放雲端給手機下載
if(SHARE_BUILD)
    target_compile_definitions(${COMPONENT_LIB} PRIVATE SHARE_BUILD=1)
endif()

# TinyUSB 要讀得到這裡的 tusb_config.h
idf_component_get_property(tusb_lib espressif__tinyusb COMPONENT_LIB)
target_include_directories(${tusb_lib} PUBLIC "${CMAKE_CURRENT_LIST_DIR}")

# USB 喇叭在高速模式要自己決定收哪個微框，見 usb_audio.c
target_link_libraries(${COMPONENT_LIB} INTERFACE "-Wl,--wrap=usbd_edpt_xfer_fifo")
