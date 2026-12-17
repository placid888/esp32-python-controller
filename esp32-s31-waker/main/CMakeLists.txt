idf_component_register(SRCS "main.c" "screen.c" "pc_screen.c" "pc_audio.c" "dither_pie.S"
                       INCLUDE_DIRS "."
                       PRIV_REQUIRES esp_wifi esp_netif esp_eth esp_event nvs_flash esp_http_server esp_timer lwip esp_lcd esp_driver_ledc esp_driver_i2c esp_psram esp_driver_jpeg esp_driver_dma esp_driver_i2s esp_driver_gpio)
