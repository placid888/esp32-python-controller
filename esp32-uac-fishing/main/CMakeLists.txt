idf_component_register(
    SRCS
        "main.c"
        "usb_descriptors.c"
        "xinput.c"
        "lcd_ui.c"
        "wow_screensaver.c"
        "wifi_udp.c"
        "wifi_prov.c"
    INCLUDE_DIRS "."
    REQUIRES
        esp_lcd
        esp_driver_spi
        esp_driver_gpio
        esp_timer
        esp_wifi
        esp_http_server
        esp_netif
        esp_event
        nvs_flash
        json
        usb
        espressif__tinyusb
)

idf_component_get_property(tusb_lib espressif__tinyusb COMPONENT_LIB)
target_include_directories(${tusb_lib} PUBLIC "${CMAKE_CURRENT_LIST_DIR}")
