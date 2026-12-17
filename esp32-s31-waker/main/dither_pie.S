// 抖色的向量版（ESP32-S31 PIE，一次 16 個像素）。算法與 pc_screen.c 的 dither_row_c 完全相同
//   a0 輸出 RGB565、a1 輸入 B G R、a2 常數（見 dither_k_t）、a3 組數（每組 16 個像素）
// 輸入、輸出、常數都要對齊 16 位元組

    .section .iram1.dither_row_pie, "ax"
    .align 4
    .global dither_row_pie
    .type   dither_row_pie, @function
dither_row_pie:
    li      a4, 8
    esp.movx.w.sar a4                   // vmul.u8 = (x * y) >> 8
    esp.vld.128.ip  q6, a2, 16          // 紅藍門檻
    esp.vld.128.ip  q7, a2, 16          // 綠門檻
    mv      a4, a2                      // 249
    addi    a5, a2, 1                   // 253
    addi    t3, a2, 2                   // 0xF8
    addi    t4, a2, 3                   // 8
    addi    t5, a2, 4                   // 0x1C
    addi    t6, a2, 5                   // 32
1:
    esp.vld.128.ip  q0, a1, 16
    esp.vld.128.ip  q1, a1, 16
    esp.vld.128.ip  q2, a1, 16
    esp.vunzipt.8   q0, q1, q2          // q0=B q1=G q2=R
    esp.vldbc.8.ip  q3, a4, 0
    esp.vldbc.8.ip  q4, a5, 0
    esp.vmul.u8     q0, q0, q3
    esp.vmul.u8     q2, q2, q3
    esp.vmul.u8     q1, q1, q4
    esp.vadd.u8     q0, q0, q6
    esp.vadd.u8     q2, q2, q6
    esp.vadd.u8     q1, q1, q7
    // 高位元組：RRRRRGGG
    esp.vldbc.8.ip  q3, t3, 0
    esp.vldbc.8.ip  q5, t4, 0
    esp.andq        q2, q2, q3
    esp.vmul.u8     q4, q1, q5
    esp.orq         q2, q2, q4
    // 低位元組：GGGBBBBB
    esp.vldbc.8.ip  q3, t5, 0
    esp.vldbc.8.ip  q5, t6, 0
    esp.andq        q1, q1, q3
    esp.vmul.u8     q0, q0, q5
    esp.vadd.u8     q1, q1, q1
    esp.vadd.u8     q1, q1, q1
    esp.vadd.u8     q1, q1, q1
    esp.orq         q0, q0, q1
    esp.vzip.8      q0, q2
    esp.vst.128.ip  q0, a0, 16
    esp.vst.128.ip  q2, a0, 16
    addi    a3, a3, -1
    bnez    a3, 1b
    ret
    .size   dither_row_pie, .-dither_row_pie
