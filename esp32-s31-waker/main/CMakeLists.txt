idf_component_register(SRCS "main.c"
                       INCLUDE_DIRS "."
                       PRIV_REQUIRES esp_wifi esp_netif esp_eth esp_event nvs_flash esp_http_server esp_timer lwip)
