use crate::boot::BootInfo;

fn word(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}
fn pair(b: &[u8]) -> Option<(u64, u64)> {
    Some((
        u64::from_be_bytes(b.get(..8)?.try_into().ok()?),
        u64::from_be_bytes(b.get(8..16)?.try_into().ok()?),
    ))
}
fn string(b: &[u8]) -> Option<&[u8]> {
    b.get(..b.iter().position(|v| *v == 0)?)
}
fn block(b: &[u8], offset: usize, length: usize) -> Option<&[u8]> {
    let start = word(b, offset)?;
    b.get(start..start.checked_add(word(b, length)?)?)
}

// virt uses two address and two size cells in the root bus.
fn parse(blob: &[u8]) -> Option<BootInfo> {
    if word(blob, 0)? != 0xd00dfeed || word(blob, 4)? != blob.len() || word(blob, 20)? < 17 {
        return None;
    }
    let strings = block(blob, 12, 32)?;
    let mut data = block(blob, 8, 36)?;
    let mut reserved = blob.get(word(blob, 16)?..word(blob, 8)?)?;
    let mut info = BootInfo::new();
    loop {
        let (addr, len) = pair(reserved)?;
        if (addr, len) == (0, 0) {
            break;
        }
        info.add(addr, len, false)?;
        reserved = reserved.get(16..)?;
    }
    let mut depth = 0usize;
    let mut node = &[][..];
    let mut reserve = false;
    let mut seen = 0;
    loop {
        let token = word(data, 0)?;
        data = data.get(4..)?;
        match token {
            1 => {
                let name = string(data)?;
                depth += 1;
                if depth == 2 {
                    node = name;
                    reserve = node == b"reserved-memory";
                }
                data = data.get((name.len() + 4) & !3..)?;
            }
            2 => {
                depth = depth.checked_sub(1)?;
            }
            3 => {
                let len = word(data, 0)?;
                let key = string(strings.get(word(data, 4)?..)?)?;
                let value = data.get(8..8 + len)?;
                data = data.get(8 + ((len + 3) & !3)..)?;
                if depth == 1 {
                    match key {
                        b"#address-cells" if word(value, 0)? == 2 => seen |= 1,
                        b"#size-cells" if word(value, 0)? == 2 => seen |= 2,
                        _ => {}
                    }
                }
                if depth == 2
                    && node == b"timer"
                    && key == b"interrupts"
                    && word(value, 12)? == 1
                    && word(value, 16)? == 14
                {
                    seen |= 4;
                }
                if key != b"reg" {
                    continue;
                }
                let ram = depth == 2 && node.starts_with(b"memory@");
                let uart = depth == 2 && node.starts_with(b"pl011@");
                let gic = depth == 2 && node.starts_with(b"intc@");
                if !(ram || uart || gic || (reserve && depth == 3)) {
                    continue;
                }
                if len == 0 || len % 16 != 0 {
                    return None;
                }
                for reg in value.chunks_exact(16) {
                    let (addr, size) = pair(reg)?;
                    if ram && addr == 0x40000000 && matches!(size, 0x4000000 | 0x8000000) {
                        seen |= 8;
                    }
                    if uart && addr == 0x9000000 && size >= 4096 {
                        seen |= 16;
                    }
                    if gic && size >= 4096 {
                        if addr == 0x8000000 {
                            seen |= 32;
                        }
                        if addr == 0x8010000 {
                            seen |= 64;
                        }
                    }
                    info.add(addr, size, ram)?;
                }
            }
            4 => {}
            9 if depth == 0 && seen == 127 => return Some(info),
            _ => return None,
        }
    }
}

#[cfg(not(test))]
pub unsafe fn load(ptr: usize) -> Option<BootInfo> {
    unsafe extern "C" {
        static image_start: u8;
        static stack_top: u8;
    }
    let limit = 0x48000000usize;
    if ptr < super::RAM_BASE || ptr % 8 != 0 || ptr.checked_add(40)? > limit {
        return None;
    }
    // SAFETY: QEMU provides the header inside initial RAM.
    let len = unsafe { u32::from_be((ptr as *const u32).add(1).read()) } as usize;
    if ptr.checked_add(len)? > limit {
        return None;
    }
    // SAFETY: QEMU guarantees a readable DTB; check the maximum bank, boot-only borrow.
    let mut info = parse(unsafe { core::slice::from_raw_parts(ptr as *const u8, len) })?;
    if !info
        .regions()
        .iter()
        .any(|r| r.usable && r.start.0 <= ptr as u64 && (ptr + len) as u64 <= r.end.0)
    {
        return None;
    }
    let start = (&raw const image_start).addr();
    info.add(
        start as u64,
        ((&raw const stack_top).addr() - start) as u64,
        false,
    )?;
    info.add(ptr as u64, len as u64, false)?;
    Some(info)
}

#[test]
fn malformed_and_high_cells() {
    let mut fixture = [0u8; 64];
    fixture[..4].copy_from_slice(&0xd00dfeedu32.to_be_bytes());
    assert!(parse(&fixture).is_none());
    assert!(pair(&fixture[..15]).is_none());
    fixture.fill(0);
    fixture[3] = 1;
    fixture[14] = 16;
    let (addr, len) = pair(&fixture).unwrap();
    let mut map = BootInfo::new();
    map.add(addr, len, false).unwrap();
    let region = map.regions()[0];
    assert!(!region.usable && region.start.0 == 1 << 32 && region.end.0 == (1 << 32) + 4096);
}
