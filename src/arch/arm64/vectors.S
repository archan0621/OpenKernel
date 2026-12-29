.section .text
.balign 2048
.global vectors
vectors:
.rept 4
    b sync
    .balign 128
.endr
    b synchronous_el1
    .balign 128
    b irq
    .balign 128
.rept 10
    b sync
    .balign 128
.endr

sync:
    mrs x0, esr_el1
    mrs x1, elr_el1
    mrs x2, far_el1
    bl arm_fault
    b .

synchronous_el1:
    sub sp, sp, #{size}
    stp x0, x1, [sp, #0]
    mrs x0, esr_el1
    mov x1, #0x56000000
    cmp x0, x1
    b.ne sync
    mov x0, #1
    b save_context
irq:
    sub sp, sp, #{size}
    stp x0, x1, [sp, #0]
    mov x0, #0
save_context:
    stp x2, x3, [sp, #16]
    stp x4, x5, [sp, #32]
    stp x6, x7, [sp, #48]
    stp x8, x9, [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]
    stp x16, x17, [sp, #128]
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    str x30, [sp, #240]
    mov x2, x0
    mrs x0, elr_el1
    mrs x1, spsr_el1
    stp x0, x1, [sp, #{pc}]
    mov x0, sp
    cbnz x2, software
    bl arm_irq
    b restore
software:
    bl arm_switch
restore:
    mov sp, x0
    ldp x0, x1, [sp, #{pc}]
    msr elr_el1, x0
    msr spsr_el1, x1
    ldr x30, [sp, #240]
    ldp x0, x1, [sp, #0]
    ldp x2, x3, [sp, #16]
    ldp x4, x5, [sp, #32]
    ldp x6, x7, [sp, #48]
    ldp x8, x9, [sp, #64]
    ldp x10, x11, [sp, #80]
    ldp x12, x13, [sp, #96]
    ldp x14, x15, [sp, #112]
    ldp x16, x17, [sp, #128]
    ldp x18, x19, [sp, #144]
    ldp x20, x21, [sp, #160]
    ldp x22, x23, [sp, #176]
    ldp x24, x25, [sp, #192]
    ldp x26, x27, [sp, #208]
    ldp x28, x29, [sp, #224]
    add sp, sp, #{size}
    eret
