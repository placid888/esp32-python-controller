/**
 * @file cyd_pins.h
 * @brief ESP32-2432S028（Guition 雙 USB v3 改版）板載硬體腳位集中定義
 */

#pragma once

#include "driver/gpio.h"
#include "driver/spi_master.h"

/* 1. 板載 2.8 吋 ST7789 橫向 320x240 TFT（HSPI / SPI2_HOST，實測 BGR 無反相） */
#define CYD_TFT_SPI_HOST    SPI2_HOST
#define CYD_TFT_PIN_MOSI    GPIO_NUM_13
#define CYD_TFT_PIN_MISO    GPIO_NUM_12
#define CYD_TFT_PIN_SCLK    GPIO_NUM_14
#define CYD_TFT_PIN_CS      GPIO_NUM_15
#define CYD_TFT_PIN_DC      GPIO_NUM_2
#define CYD_TFT_PIN_RST     GPIO_NUM_NC
#define CYD_TFT_PIN_BL      GPIO_NUM_21  /* 高電位點亮，LEDC PWM 5kHz */

#define CYD_SCREEN_W        320
#define CYD_SCREEN_H        240

/* 2. 板載 XPT2046 電阻式觸控（獨立軟體 SPI） */
#define CYD_TOUCH_PIN_CLK   GPIO_NUM_25
#define CYD_TOUCH_PIN_MOSI  GPIO_NUM_32
#define CYD_TOUCH_PIN_MISO  GPIO_NUM_39  /* 僅輸入 */
#define CYD_TOUCH_PIN_CS    GPIO_NUM_33
#define CYD_TOUCH_PIN_IRQ   GPIO_NUM_36  /* 僅輸入，低電位觸發 */

/* 3. 板載背面 5050 RGB 三色狀態燈（低電位點亮 Active-LOW） */
#define CYD_RGB_PIN_R       GPIO_NUM_4
#define CYD_RGB_PIN_G       GPIO_NUM_16
#define CYD_RGB_PIN_B       GPIO_NUM_17
