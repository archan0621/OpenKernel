use crate::boot::{BootInfo, Framebuffer, Phys};

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn wide(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

fn parse(base: u64, bytes: &[u8]) -> Option<BootInfo> {
    if base % 8 != 0
        || bytes.len() % 8 != 0
        || word(bytes, 0)? as usize != bytes.len()
        || word(bytes, 4)? != 0
    {
        return None;
    }
    let mut info = BootInfo::new();
    info.add(base, bytes.len() as u64, false)?;
    let mut rest = bytes.get(8..)?;
    loop {
        let kind = word(rest, 0)?;
        let size = word(rest, 4)? as usize;
        if size < 8 {
            return None;
        }
        let tag = rest.get(..size)?;
        rest = rest.get(size.checked_add(7)? & !7..)?;
        match kind {
            0 => {
                return (size == 8 && rest.is_empty() && info.regions().iter().any(|r| r.usable))
                    .then_some(info);
            }
            3 => {
                let start = word(tag, 8)?;
                info.add(
                    start.into(),
                    word(tag, 12)?.checked_sub(start)?.into(),
                    false,
                )?;
            }
            6 => {
                let stride = word(tag, 8)? as usize;
                let entries = tag.get(16..)?;
                if stride < 24 || entries.len() % stride != 0 || word(tag, 12)? != 0 {
                    return None;
                }
                for entry in entries.chunks_exact(stride) {
                    info.add(wide(entry, 0)?, wide(entry, 8)?, word(entry, 16)? == 1)?;
                }
            }
            8 => {
                if tag.len() < 32 {
                    return None;
                }
                let fb = Framebuffer {
                    base: Phys(wide(tag, 8)?),
                    pitch: word(tag, 16)?,
                    width: word(tag, 20)?,
                    height: word(tag, 24)?,
                    depth: tag[28],
                };
                info.add(fb.base.0, u64::from(fb.pitch) * u64::from(fb.height), false)?;
                if tag[29] == 1 {
                    info.display = Some(fb);
                }
            }
            _ => {}
        }
    }
}

#[cfg(not(test))]
pub unsafe fn load(ptr: *const u8) -> Option<BootInfo> {
    unsafe extern "C" {
        static kernel_end: u8;
    }
    if ptr.is_null() || ptr.addr() % 8 != 0 {
        return None;
    }
    // SAFETY: GRUB supplies an aligned, readable Multiboot header.
    let len = unsafe { ptr.cast::<u32>().read() } as usize;
    ptr.addr().checked_add(len)?;
    if len > isize::MAX as usize {
        return None;
    }
    // SAFETY: entry contract guarantees the advertised buffer is mapped and immutable during parsing.
    let mut info = parse(ptr.addr() as u64, unsafe {
        core::slice::from_raw_parts(ptr, len)
    })?;
    info.add(0, (&raw const kernel_end).addr() as u64, false)?;
    info.add(0x8f0000, 65536, false)?;
    Some(info)
}

#[test]
fn checked_map() {
    let mut bytes = [0u8; 56];
    bytes[0] = 56;
    bytes[8] = 6;
    bytes[12] = 40;
    bytes[16] = 24;
    bytes[28] = 1;
    bytes[33] = 16;
    bytes[40] = 1;
    bytes[52] = 8;
    let info = parse(8, &bytes).unwrap();
    assert_eq!(info.regions()[1].start, Phys(1 << 32));
    assert!(parse(1, &bytes).is_none());
    assert!(parse(8, &bytes[..48]).is_none());
    bytes[12] = 41;
    assert!(parse(8, &bytes).is_none());
    bytes[12] = 40;
    bytes[24..32].fill(255);
    assert!(parse(8, &bytes).is_none());
}
