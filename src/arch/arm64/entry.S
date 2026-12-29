.section .text.boot,"ax"
.global _start
_start:
    msr daifset, #15
    ldr x1, =stack_top
    mov sp, x1
    ldr x1, =bss_start
    ldr x2, =bss_end
1:  cmp x1, x2
    b.hs 2f
    stp xzr, xzr, [x1], #16
    b 1b
2:  ldr x1, =mode
    mrs x2, CurrentEL
    bl arm_main
3:  wfi
    b 3b
