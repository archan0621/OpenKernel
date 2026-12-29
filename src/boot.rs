#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Phys(pub u64);

impl Phys {
    pub fn address(self) -> Option<usize> {
        self.0.try_into().ok()
    }
}

#[derive(Clone, Copy, Default)]
pub struct Region {
    pub start: Phys,
    pub end: Phys,
    pub usable: bool,
}

#[derive(Clone, Copy)]
pub struct Framebuffer {
    pub base: Phys,
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
    pub depth: u8,
}

pub struct BootInfo {
    regions: [Region; 128],
    count: usize,
    pub display: Option<Framebuffer>,
}

impl BootInfo {
    pub fn new() -> Self {
        Self {
            regions: [Region::default(); 128],
            count: 0,
            display: None,
        }
    }
    pub fn add(&mut self, start: u64, len: u64, usable: bool) -> Option<()> {
        let end = start.checked_add(len)?;
        if len != 0 {
            *self.regions.get_mut(self.count)? = Region {
                start: Phys(start),
                end: Phys(end),
                usable,
            };
            self.count += 1;
        }
        Some(())
    }
    pub fn regions(&self) -> &[Region] {
        &self.regions[..self.count]
    }
}
