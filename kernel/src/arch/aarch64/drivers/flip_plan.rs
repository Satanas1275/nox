//! Pure userspace-alias validation for the experimental DPU double buffer.

pub const USER_ABL_FRAMEBUFFER_BASE: u64 = 0x0200_0000;
pub const USER_HEAP_FRAMEBUFFER_BASE: u64 = 0x0300_0000;
pub const ABL_FRAMEBUFFER_ADDRESS: u32 = 0x5c00_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetError {
    InvalidAlias(u64),
    AlreadyDisplayed,
    InvalidHeap(u32),
}

/// Resolve only the two aliases installed by process::start. No arbitrary EL0
/// integer can become a DPU physical source address.
pub const fn target_address(
    alias: u64,
    heap_address: u32,
    displayed_address: u32,
) -> Result<u32, TargetError> {
    if heap_address == 0 || heap_address & 0xfff != 0 || heap_address == ABL_FRAMEBUFFER_ADDRESS {
        return Err(TargetError::InvalidHeap(heap_address));
    }
    let target = match alias {
        USER_ABL_FRAMEBUFFER_BASE => ABL_FRAMEBUFFER_ADDRESS,
        USER_HEAP_FRAMEBUFFER_BASE => heap_address,
        _ => return Err(TargetError::InvalidAlias(alias)),
    };
    if target == displayed_address {
        return Err(TargetError::AlreadyDisplayed);
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAP: u32 = 0x7500_0000;

    #[test]
    fn resolves_only_the_two_installed_framebuffer_aliases() {
        assert_eq!(
            target_address(USER_HEAP_FRAMEBUFFER_BASE, HEAP, ABL_FRAMEBUFFER_ADDRESS),
            Ok(HEAP)
        );
        assert_eq!(
            target_address(USER_ABL_FRAMEBUFFER_BASE, HEAP, HEAP),
            Ok(ABL_FRAMEBUFFER_ADDRESS)
        );
        for alias in [
            0,
            1,
            USER_HEAP_FRAMEBUFFER_BASE + 4096,
            0x5c00_0000,
            u64::MAX,
        ] {
            assert_eq!(
                target_address(alias, HEAP, ABL_FRAMEBUFFER_ADDRESS),
                Err(TargetError::InvalidAlias(alias))
            );
        }
    }

    #[test]
    fn rejects_repainting_the_current_front_as_a_completed_flip() {
        assert_eq!(
            target_address(USER_HEAP_FRAMEBUFFER_BASE, HEAP, HEAP),
            Err(TargetError::AlreadyDisplayed)
        );
        assert_eq!(
            target_address(USER_ABL_FRAMEBUFFER_BASE, HEAP, ABL_FRAMEBUFFER_ADDRESS),
            Err(TargetError::AlreadyDisplayed)
        );
    }

    #[test]
    fn rejects_unsafe_heap_identities() {
        for heap in [0, HEAP + 1, ABL_FRAMEBUFFER_ADDRESS] {
            assert_eq!(
                target_address(USER_HEAP_FRAMEBUFFER_BASE, heap, ABL_FRAMEBUFFER_ADDRESS),
                Err(TargetError::InvalidHeap(heap))
            );
        }
    }
}
