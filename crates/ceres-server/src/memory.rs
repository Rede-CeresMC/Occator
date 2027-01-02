//! Who gives the memory: mimalloc and, for the biggest pieces, the system. The memory of a plugin is one
//! piece that grows: on Linux the system makes it longer where it is, and mimalloc would copy all of it in
//! the middle of a tick.

use mimalloc::MiMalloc;
use std::alloc::{GlobalAlloc, Layout, System};

pub struct Memory;

/// From here on the system always gives pages of their own (the most `M_MMAP_THRESHOLD` of glibc gets to).
const BIG: usize = 32 * 1024 * 1024;

// SAFETY: each piece goes back to who gave it, because its size says who that was, and `realloc` moves the
// ones that cross the line
unsafe impl GlobalAlloc for Memory {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        unsafe { if l.size() < BIG { MiMalloc.alloc(l) } else { System.alloc(l) } }
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        unsafe { if l.size() < BIG { MiMalloc.alloc_zeroed(l) } else { System.alloc_zeroed(l) } }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { if l.size() < BIG { MiMalloc.dealloc(p, l) } else { System.dealloc(p, l) } }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        unsafe {
            match (l.size() < BIG, size < BIG) {
                (true, true) => MiMalloc.realloc(p, l, size),
                (false, false) => System.realloc(p, l, size),
                _ => {
                    let new = self.alloc(Layout::from_size_align_unchecked(size, l.align()));
                    if !new.is_null() {
                        std::ptr::copy_nonoverlapping(p, new, l.size().min(size));
                        self.dealloc(p, l);
                    }
                    new
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_keeps_what_it_has_on_both_sides_of_the_line() {
        let mut v: Vec<u8> = (0..251).cycle().take(BIG / 2).collect();
        for size in [BIG - 1, BIG, BIG * 3, BIG + 7, BIG - 9, 1000] {
            v.resize(size, 7);
            v.shrink_to_fit();
            assert!(v.iter().take(BIG / 2).enumerate().all(|(i, b)| *b as usize == i % 251), "{size}");
        }
        assert!(vec![0u8; BIG * 2].iter().all(|b| *b == 0));
    }
}
