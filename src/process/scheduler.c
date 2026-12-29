#include "process/scheduler.h"
#include <stddef.h>
_Static_assert(TASK_BLOCKED == 2 && TASK_TERMINATED == 3, "Rust task state ABI");
_Static_assert(sizeof(task_struct_t)==92 && offsetof(task_struct_t, next)==76 && offsetof(task_struct_t, esp)==40, "Rust task ABI");
#include "process/task.h"
#include "arch/x86/idt.h"
#include "drivers/console/console.h"
#include <stddef.h>

// Interrupt frame structure (from irq.asm)
// Stack layout after pusha and segment registers:
struct interrupt_frame {
    uint32_t gs, fs, es, ds;                          // Segment registers
    uint32_t edi, esi, ebp, esp, ebx, edx, ecx, eax;  // pusha order
    uint32_t int_no, err_code;                        // Interrupt number and error code
    uint32_t eip, cs, eflags;                         // CPU pushed
    uint32_t useresp, ss;                             // User mode (if applicable)
} __attribute__((packed));

// 라운드 로빈 큐
static task_struct_t* ready_queue_head = NULL;
static task_struct_t* ready_queue_tail = NULL;
static task_struct_t* sleep_queue_head = NULL;
static task_struct_t* sleep_queue_tail = NULL;
static task_struct_t* terminated_queue_head = NULL;
static task_struct_t* terminated_queue_tail = NULL;
static task_struct_t* current_task = NULL;
static uint32_t total_tasks = 0;
static uint32_t sleeping_tasks = 0;
static uint32_t blocked_tasks = 0;
static uint32_t terminated_tasks = 0;
static uint32_t scheduler_ticks = 0;

static bool scheduler_tick_reached(uint32_t now, uint32_t target) {
    return (int32_t)(now - target) >= 0;
}

static void scheduler_enqueue_task(task_struct_t* task) {
    task->next = NULL;
    task->prev = ready_queue_tail;

    if (ready_queue_tail) {
        ready_queue_tail->next = task;
    } else {
        ready_queue_head = task;
    }

    ready_queue_tail = task;
    total_tasks++;
}

static task_struct_t* scheduler_dequeue_task(void) {
    task_struct_t* task = ready_queue_head;
    if (!task) {
        return NULL;
    }

    ready_queue_head = task->next;
    if (ready_queue_head) {
        ready_queue_head->prev = NULL;
    } else {
        ready_queue_tail = NULL;
    }

    task->next = NULL;
    task->prev = NULL;

    if (total_tasks > 0) {
        total_tasks--;
    }

    return task;
}

static void scheduler_enqueue_sleeping_task(task_struct_t* task) {
    if (!task || task->pid == 0 || task->waiting_for_timer) {
        return;
    }

    task->next = NULL;
    task->prev = sleep_queue_tail;
    task->waiting_for_timer = true;

    if (sleep_queue_tail) {
        sleep_queue_tail->next = task;
    } else {
        sleep_queue_head = task;
    }

    sleep_queue_tail = task;
    sleeping_tasks++;
}

static void scheduler_remove_sleeping_task(task_struct_t* task) {
    if (!task || !task->waiting_for_timer) {
        return;
    }

    if (task->prev) {
        task->prev->next = task->next;
    } else {
        sleep_queue_head = task->next;
    }

    if (task->next) {
        task->next->prev = task->prev;
    } else {
        sleep_queue_tail = task->prev;
    }

    task->next = NULL;
    task->prev = NULL;
    task->waiting_for_timer = false;
    task->wake_tick = 0;

    if (sleeping_tasks > 0) {
        sleeping_tasks--;
    }
}

static void scheduler_wake_sleeping_tasks(void) {
    task_struct_t* task = sleep_queue_head;

    while (task) {
        task_struct_t* next = task->next;

        if (scheduler_tick_reached(scheduler_ticks, task->wake_tick)) {
            scheduler_remove_sleeping_task(task);
            task->state = TASK_READY;
            task->time_remaining = task->time_slice;
            scheduler_enqueue_task(task);
        }

        task = next;
    }
}

static void scheduler_enqueue_terminated_task(task_struct_t* task) {
    if (!task || task->pid == 0) {
        return;
    }

    task->next = NULL;
    task->prev = terminated_queue_tail;

    if (terminated_queue_tail) {
        terminated_queue_tail->next = task;
    } else {
        terminated_queue_head = task;
    }

    terminated_queue_tail = task;
    terminated_tasks++;
}

static task_struct_t* scheduler_dequeue_terminated_task(void) {
    task_struct_t* task = terminated_queue_head;
    if (!task) {
        return NULL;
    }

    terminated_queue_head = task->next;
    if (terminated_queue_head) {
        terminated_queue_head->prev = NULL;
    } else {
        terminated_queue_tail = NULL;
    }

    task->next = NULL;
    task->prev = NULL;

    if (terminated_tasks > 0) {
        terminated_tasks--;
    }

    return task;
}

void scheduler_init(void) {
    console_puts("[SCHEDULER] Initializing round-robin scheduler...\n");
    
    ready_queue_head = NULL;
    ready_queue_tail = NULL;
    sleep_queue_head = NULL;
    sleep_queue_tail = NULL;
    terminated_queue_head = NULL;
    terminated_queue_tail = NULL;
    total_tasks = 0;
    sleeping_tasks = 0;
    blocked_tasks = 0;
    terminated_tasks = 0;
    scheduler_ticks = 0;
    
    // 현재 태스크는 커널 태스크
    current_task = task_get_kernel_task();
    
    console_puts("[SCHEDULER] Scheduler initialized\n");
}

task_struct_t* scheduler_get_current_task(void) {
    return current_task;
}

void scheduler_set_current_task(task_struct_t* task) {
    current_task = task;
}

void scheduler_add_task(task_struct_t* task) {
    if (!task) {
        return;
    }
    
    // 태스크를 READY 상태로 설정
    task_set_state(task, TASK_READY);
    
    scheduler_enqueue_task(task);
    
    console_puts("[SCHEDULER] Added task '");
    console_puts(task->name);
    console_puts("' to ready queue\n");
}

void scheduler_remove_task(task_struct_t* task) {
    if (!task) {
        return;
    }

    bool found = false;
    task_struct_t* current = ready_queue_head;
    while (current) {
        if (current == task) {
            found = true;
            break;
        }
        current = current->next;
    }

    if (!found) {
        return;
    }
    
    // 큐에서 제거
    if (task->prev) {
        task->prev->next = task->next;
    } else {
        ready_queue_head = task->next;
    }
    
    if (task->next) {
        task->next->prev = task->prev;
    } else {
        ready_queue_tail = task->prev;
    }
    
    task->next = NULL;
    task->prev = NULL;
    
    if (total_tasks > 0) {
        total_tasks--;
    }
    
    console_puts("[SCHEDULER] Removed task '");
    console_puts(task->name);
    console_puts("' from ready queue\n");
}

void scheduler_tick(void) {
    // ⚠️ 더 이상 사용 안 함!
    // 타이머 IRQ에서 직접 scheduler_irq_handler를 호출함
    console_puts("[SCHEDULER] WARNING: scheduler_tick() is deprecated!\n");
}

// ⚠️ 주의: 이 함수는 더 이상 직접 호출하지 않음!
// 태스크 전환은 오직 scheduler_irq_handler를 통해서만 발생
void schedule(void) {
    console_puts("[SCHEDULER] WARNING: schedule() is deprecated! Use IRQ-based scheduling.\n");
}

uint32_t scheduler_get_total_tasks(void) {
    return total_tasks;
}

uint32_t scheduler_get_ticks(void) {
    return scheduler_ticks;
}

void scheduler_yield_current_task(void) {
    idt_disable_interrupts();

    if (current_task && current_task->pid != 0 && current_task->state == TASK_RUNNING) {
        current_task->time_remaining = 0;
    }

    idt_enable_interrupts();
}

void scheduler_sleep_current_task(uint32_t ticks) {
    if (ticks == 0) {
        scheduler_yield_current_task();
        return;
    }

    idt_disable_interrupts();

    if (current_task && current_task->pid != 0 && current_task->state == TASK_RUNNING) {
        current_task->state = TASK_BLOCKED;
        current_task->wake_tick = scheduler_ticks + ticks;
        current_task->time_remaining = 0;
        scheduler_enqueue_sleeping_task(current_task);
    }

    idt_enable_interrupts();
}

void scheduler_block_current_task(void) {
    idt_disable_interrupts();

    if (current_task && current_task->pid != 0 && current_task->state == TASK_RUNNING) {
        current_task->state = TASK_BLOCKED;
        current_task->wake_tick = 0;
        current_task->time_remaining = 0;
        blocked_tasks++;
    }

    idt_enable_interrupts();
}

void scheduler_unblock_task(task_struct_t* task) {
    if (!task || task->pid == 0) {
        return;
    }

    idt_disable_interrupts();

    if (task->state == TASK_BLOCKED) {
        if (task->waiting_for_timer) {
            scheduler_remove_sleeping_task(task);
        } else if (blocked_tasks > 0) {
            blocked_tasks--;
        }

        task->state = TASK_READY;
        task->time_remaining = task->time_slice;
        scheduler_enqueue_task(task);
    }

    idt_enable_interrupts();
}

void scheduler_reap_terminated_tasks(void) {
    for (;;) {
        idt_disable_interrupts();
        task_struct_t* task = scheduler_dequeue_terminated_task();
        idt_enable_interrupts();

        if (!task) {
            return;
        }

        task_destroy(task);
    }
}

void scheduler_print_status(void) {
    console_puts("[SCHEDULER] Status:\n");
    console_puts("  Total tasks in ready queue: ");
    
    uint32_t count = total_tasks;
    char buf[12];
    int idx = 0;
    if (count == 0) {
        console_putc('0');
    } else {
        while (count > 0 && idx < 11) {
            buf[idx++] = (char)('0' + (count % 10));
            count /= 10;
        }
        while (idx--) console_putc(buf[idx]);
    }
    console_puts("\n");
    
    console_puts("  Current task: ");
    if (current_task) {
        console_puts(current_task->name);
        console_puts(" (PID ");
        
        uint32_t pid = current_task->pid;
        idx = 0;
        if (pid == 0) {
            console_putc('0');
        } else {
            while (pid > 0 && idx < 11) {
                buf[idx++] = (char)('0' + (pid % 10));
                pid /= 10;
            }
            while (idx--) console_putc(buf[idx]);
        }
        console_puts(")");
    } else {
        console_puts("None");
    }
    console_puts("\n");
    
    console_puts("  Scheduler ticks: ");
    count = scheduler_ticks;
    idx = 0;
    if (count == 0) {
        console_putc('0');
    } else {
        while (count > 0 && idx < 11) {
            buf[idx++] = (char)('0' + (count % 10));
            count /= 10;
        }
        while (idx--) console_putc(buf[idx]);
    }
    console_puts("\n");

    console_puts("  Sleeping tasks: ");
    count = sleeping_tasks;
    idx = 0;
    if (count == 0) {
        console_putc('0');
    } else {
        while (count > 0 && idx < 11) {
            buf[idx++] = (char)('0' + (count % 10));
            count /= 10;
        }
        while (idx--) console_putc(buf[idx]);
    }
    console_puts("\n");

    console_puts("  Blocked tasks: ");
    count = blocked_tasks;
    idx = 0;
    if (count == 0) {
        console_putc('0');
    } else {
        while (count > 0 && idx < 11) {
            buf[idx++] = (char)('0' + (count % 10));
            count /= 10;
        }
        while (idx--) console_putc(buf[idx]);
    }
    console_puts("\n");

    console_puts("  Terminated tasks pending cleanup: ");
    count = terminated_tasks;
    idx = 0;
    if (count == 0) {
        console_putc('0');
    } else {
        while (count > 0 && idx < 11) {
            buf[idx++] = (char)('0' + (count % 10));
            count /= 10;
        }
        while (idx--) console_putc(buf[idx]);
    }
    console_puts("\n");
    
    // Ready 큐의 모든 태스크 출력
    if (ready_queue_head) {
        console_puts("  Ready queue:\n");
        task_struct_t* task = ready_queue_head;
        while (task) {
            console_puts("    - ");
            console_puts(task->name);
            console_puts(" (PID ");
            
            uint32_t pid = task->pid;
            idx = 0;
            if (pid == 0) {
                console_putc('0');
            } else {
                while (pid > 0 && idx < 11) {
                    buf[idx++] = (char)('0' + (pid % 10));
                    pid /= 10;
                }
                while (idx--) console_putc(buf[idx]);
            }
            console_puts(")\n");
            
            task = task->next;
        }
    }
}

// ✅ IRQ0 (타이머) 핸들러 - 인터럽트 기반 스케줄링
// 반환값: 새로운 esp (태스크 전환 시) 또는 원래 esp (전환 안함)
uint32_t scheduler_irq_handler(void* frame_ptr) {
    struct interrupt_frame* frame = (struct interrupt_frame*)frame_ptr;
    extern uint32_t pc_timer_event(void);
    scheduler_ticks = pc_timer_event();
    
    if (!current_task) {
        // 스택 포인터는 frame 자체를 가리킴
        return (uint32_t)frame;
    }
    
    // 타임 슬라이스 감소
    scheduler_wake_sleeping_tasks();

    if (current_task->pid == 0 && ready_queue_head) {
        current_task->time_remaining = 0;
    }

    if (current_task->state == TASK_RUNNING && current_task->time_remaining > 0) {
        current_task->time_remaining--;
    }
    
    // 타임 슬라이스가 끝나면 스케줄링
    if (current_task->time_remaining == 0) {
        task_struct_t* old_task = current_task;
        task_struct_t* new_task = NULL;
        
        // 현재 태스크의 ESP 저장
        // frame은 이미 pusha/push 세그먼트 후의 스택을 가리킴
        old_task->esp = (uint32_t*)frame;
        
        // 현재 태스크가 아직 실행 가능하면 큐의 끝으로 이동
        if (old_task->state == TASK_RUNNING) {
            old_task->state = TASK_READY;
            old_task->time_remaining = old_task->time_slice;
            
            // 커널 태스크가 아니면 큐에 다시 추가
            if (old_task->pid != 0) {
                scheduler_enqueue_task(old_task);
            }
        } else if (old_task->state == TASK_TERMINATED) {
            scheduler_enqueue_terminated_task(old_task);
        }
        
        // 다음 태스크 선택
        new_task = scheduler_dequeue_task();
        if (!new_task) {
            // Ready 큐가 비어있으면 커널 태스크
            new_task = task_get_kernel_task();
        }
        
        // 태스크 전환
        if (new_task && new_task != old_task) {
            new_task->state = TASK_RUNNING;
            current_task = new_task;
            
            // 새 태스크의 esp 반환
            return (uint32_t)new_task->esp;
        } else {
            // 전환 안함
            if (old_task->state == TASK_READY) {
                old_task->state = TASK_RUNNING;
            }
            return (uint32_t)frame;
        }
    }
    
    // 타임 슬라이스가 남아있으면 현재 태스크 계속 실행
    return (uint32_t)frame;
}
