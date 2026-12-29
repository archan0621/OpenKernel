ARCH ?= x86
PLATFORM ?= pc
BUILD_DIR = build
NASM = nasm
LD = x86_64-elf-ld
GRUB_MKRESCUE = i686-elf-grub-mkrescue
QEMU = qemu-system-i386
ISO = $(BUILD_DIR)/archanOS.iso
ELF = $(BUILD_DIR)/kernel.elf
RUST_LIB = target/i386/release/libopenkernel.a
OBJS = $(addprefix $(BUILD_DIR)/,boot.o gdt_flush.o idt_flush.o isr.o irq.o)
MODE ?= 0

.PHONY: all clean rebuild run test FORCE unit
all: $(ISO)

$(BUILD_DIR)/%.o: src/arch/x86/%.asm
	@mkdir -p $(BUILD_DIR)
	$(NASM) -f elf32 $< -o $@

$(BUILD_DIR)/boot.o: src/boot.asm FORCE
	@mkdir -p $(BUILD_DIR)
	$(NASM) -f elf32 -DMODE=$(MODE) $< -o $@

$(RUST_LIB): FORCE
	cargo build --locked --release --target i386.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem

$(ELF): $(OBJS) $(RUST_LIB) linker.ld
	$(LD) -m elf_i386 -T linker.ld -z noexecstack --gc-sections -o $@ $(OBJS) $(RUST_LIB)

$(ISO): $(ELF) res/grub.cfg
	mkdir -p $(BUILD_DIR)/iso/boot/grub
	cp $(ELF) $(BUILD_DIR)/iso/boot/kernel.bin
	cp res/grub.cfg $(BUILD_DIR)/iso/boot/grub/
	$(GRUB_MKRESCUE) -o $@ $(BUILD_DIR)/iso

run: all
	$(QEMU) -cdrom $(ISO) -no-reboot -no-shutdown -serial stdio

unit:
	@mkdir -p build
	rustc --edition=2024 --test tests/core.rs -o build/unit
	build/unit

test: unit
	$(MAKE) BUILD_DIR=build/test MODE=1
	python3 tests/qemu.py build/test/archanOS.iso
	$(MAKE) BUILD_DIR=build/panic MODE=2
	python3 tests/qemu.py build/panic/archanOS.iso panic
	$(MAKE) BUILD_DIR=build/fault MODE=3
	python3 tests/qemu.py build/fault/archanOS.iso fault
	$(MAKE) BUILD_DIR=build/page MODE=4
	python3 tests/qemu.py build/page/archanOS.iso page

clean:
	rm -rf build

rebuild: clean
	$(MAKE) all
