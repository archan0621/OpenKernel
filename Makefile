ARCH ?= x86
PLATFORM ?= pc
BUILD_DIR = build
MODE ?= 0
export CARGO_TARGET_DIR ?= target
.PHONY: all clean rebuild run test FORCE unit
all:
ifeq ($(ARCH)-$(PLATFORM),arm64-qemu_virt)
BUILD_DIR = build/arm64
TARGET = aarch64-unknown-none-softfloat
TOOLS = $(shell rustc --print sysroot)/lib/rustlib/$(shell rustc -vV | sed -n 's/^host: //p')/bin
QEMU = qemu-system-aarch64 -machine virt,gic-version=2 -cpu cortex-a53 -smp 1 -m 128M
all: $(BUILD_DIR)/kernel.bin

$(BUILD_DIR)/kernel.bin: FORCE
	mkdir -p $(BUILD_DIR)
	cargo build --locked --release --target $(TARGET) $(CARGO_FLAGS)
	$(TOOLS)/rust-lld -flavor gnu -T arm64.ld --gc-sections --defsym=mode=$(MODE) -o $(BUILD_DIR)/kernel.elf $(CARGO_TARGET_DIR)/$(TARGET)/release/libopenkernel.a
	$(TOOLS)/llvm-objcopy -O binary $(BUILD_DIR)/kernel.elf $@

run: all
	$(QEMU) -nographic -kernel $(BUILD_DIR)/kernel.bin

test: unit
	$(MAKE) BUILD_DIR=build/arm64/test MODE=1
	python3 tests/qemu.py build/arm64/test/kernel.bin arm
	$(MAKE) BUILD_DIR=build/arm64/panic MODE=2
	python3 tests/qemu.py build/arm64/panic/kernel.bin arm-panic
	$(MAKE) BUILD_DIR=build/arm64/fault MODE=3
	python3 tests/qemu.py build/arm64/fault/kernel.bin arm-fault
	$(MAKE) BUILD_DIR=build/arm64/page MODE=4
	python3 tests/qemu.py build/arm64/page/kernel.bin arm-page
else ifeq ($(ARCH)-$(PLATFORM),x86-pc)
NASM = nasm
ifeq ($(shell uname -s),Linux)
LD = ld
GRUB_MKRESCUE = grub-mkrescue
else
LD = x86_64-elf-ld
GRUB_MKRESCUE = i686-elf-grub-mkrescue
endif
QEMU = qemu-system-i386
ISO = $(BUILD_DIR)/archanOS.iso
ELF = $(BUILD_DIR)/kernel.elf
RUST_LIB = $(CARGO_TARGET_DIR)/i386/release/libopenkernel.a
OBJS = $(addprefix $(BUILD_DIR)/,boot.o gdt_flush.o idt_flush.o isr.o irq.o)
all: $(ISO)

$(BUILD_DIR)/%.o: src/arch/x86/%.asm
	@mkdir -p $(BUILD_DIR)
	$(NASM) -f elf32 $< -o $@

$(BUILD_DIR)/boot.o: src/boot.asm FORCE
	@mkdir -p $(BUILD_DIR)
	$(NASM) -f elf32 -DMODE=$(MODE) $< -o $@

$(RUST_LIB): FORCE
	cargo build --locked --release --target i386.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem $(CARGO_FLAGS)

$(ELF): $(OBJS) $(RUST_LIB) linker.ld
	$(LD) -m elf_i386 -T linker.ld -z noexecstack --gc-sections -o $@ $(OBJS) $(RUST_LIB)

$(ISO): $(ELF) res/grub.cfg
	mkdir -p $(BUILD_DIR)/iso/boot/grub
	cp $(ELF) $(BUILD_DIR)/iso/boot/kernel.bin
	cp res/grub.cfg $(BUILD_DIR)/iso/boot/grub/
	$(GRUB_MKRESCUE) -o $@ $(BUILD_DIR)/iso

run: all
	$(QEMU) -cdrom $(ISO) -no-reboot -no-shutdown -serial stdio


test: unit
	$(MAKE) BUILD_DIR=build/test MODE=1
	python3 tests/qemu.py build/test/archanOS.iso
	$(MAKE) BUILD_DIR=build/panic MODE=2
	python3 tests/qemu.py build/panic/archanOS.iso panic
	$(MAKE) BUILD_DIR=build/fault MODE=3
	python3 tests/qemu.py build/fault/archanOS.iso fault
	$(MAKE) BUILD_DIR=build/page MODE=4
	python3 tests/qemu.py build/page/archanOS.iso page

else
$(error Unsupported ARCH/PLATFORM)
endif

unit:
	python3 -B -m unittest discover -s tests
	@mkdir -p build
	rustc --edition=2024 --test tests/core.rs -o build/unit
	build/unit

clean:
	rm -rf build

.PHONY: clock-compare
clock-compare: unit
	python3 -B tests/compare.py

.PHONY: clock-compare-bd
clock-compare-bd: unit
	python3 -B tests/compare_bd.py

rebuild: clean
	$(MAKE) all

.PHONY: timer-verify timer-compare timer-report timer-help
timer-verify:
	python3 -B tests/timers.py verify $(TIMER_ARCH)
timer-compare:
	python3 -B tests/timers.py compare
timer-report:
	python3 -B tests/timers.py report
timer-help:
	@echo "timer-verify: host oracle and IRQ smoke; timer-compare: two clean campaigns; timer-report: offline paired analysis"
