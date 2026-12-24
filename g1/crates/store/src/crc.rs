//! CRC32C (Castagnoli) checksums for page integrity verification.
//!
//! Uses the CPU's CRC32C instructions when present (SSE4.2 on x86-64, the CRC extension on
//! AArch64), detected once at runtime, and a portable slicing-by-8 table otherwise. Every path
//! computes the same checksum, so stores move freely between machines.

const POLY: u32 = 0x82F6_3B78;

const TABLES: [[u32; 256]; 8] = make_tables();

const fn make_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ POLY;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }
    let mut t = 1usize;
    while t < 8 {
        let mut i = 0usize;
        while i < 256 {
            let prev = tables[t - 1][i];
            tables[t][i] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            i += 1;
        }
        t += 1;
    }
    tables
}

pub(crate) fn crc32c(bytes: &[u8]) -> u32 {
    !hw::update(!0u32, bytes).unwrap_or_else(|| update_portable(!0u32, bytes))
}

fn update_portable(mut crc: u32, bytes: &[u8]) -> u32 {
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        let lo = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) ^ crc;
        crc = TABLES[7][(lo & 0xFF) as usize]
            ^ TABLES[6][((lo >> 8) & 0xFF) as usize]
            ^ TABLES[5][((lo >> 16) & 0xFF) as usize]
            ^ TABLES[4][(lo >> 24) as usize]
            ^ TABLES[3][word[4] as usize]
            ^ TABLES[2][word[5] as usize]
            ^ TABLES[1][word[6] as usize]
            ^ TABLES[0][word[7] as usize];
    }
    for &byte in rest {
        crc = (crc >> 8) ^ TABLES[0][((crc ^ u32::from(byte)) & 0xFF) as usize];
    }
    crc
}

#[cfg(target_arch = "x86_64")]
mod hw {
    use std::arch::x86_64::{_mm_crc32_u8, _mm_crc32_u64};

    pub(super) fn update(crc: u32, bytes: &[u8]) -> Option<u32> {
        if !std::arch::is_x86_feature_detected!("sse4.2") {
            return None;
        }
        // SAFETY: SSE4.2 support was detected just above.
        Some(unsafe { update_sse42(crc, bytes) })
    }

    #[target_feature(enable = "sse4.2")]
    fn update_sse42(crc: u32, bytes: &[u8]) -> u32 {
        let (words, rest) = bytes.as_chunks::<8>();
        let mut crc = u64::from(crc);
        for word in words {
            crc = _mm_crc32_u64(crc, u64::from_le_bytes(*word));
        }
        let mut crc = crc as u32;
        for &byte in rest {
            crc = _mm_crc32_u8(crc, byte);
        }
        crc
    }
}

#[cfg(target_arch = "aarch64")]
mod hw {
    use std::arch::aarch64::{__crc32cb, __crc32cd};

    pub(super) fn update(crc: u32, bytes: &[u8]) -> Option<u32> {
        if !std::arch::is_aarch64_feature_detected!("crc") {
            return None;
        }
        // SAFETY: the CRC extension was detected just above.
        Some(unsafe { update_crc(crc, bytes) })
    }

    #[target_feature(enable = "crc")]
    fn update_crc(crc: u32, bytes: &[u8]) -> u32 {
        let (words, rest) = bytes.as_chunks::<8>();
        let mut crc = crc;
        for word in words {
            crc = __crc32cd(crc, u64::from_le_bytes(*word));
        }
        for &byte in rest {
            crc = __crc32cb(crc, byte);
        }
        crc
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod hw {
    pub(super) fn update(_crc: u32, _bytes: &[u8]) -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{crc32c, update_portable};

    #[test]
    fn matches_standard_check_vector() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        assert_eq!(!update_portable(!0, b"123456789"), 0xE306_9283);
    }

    #[test]
    fn empty_input_is_zero() {
        assert_eq!(crc32c(b""), 0);
    }

    #[test]
    fn detects_single_bit_flip() {
        let mut data = *b"hello bitrot world";
        let before = crc32c(&data);
        data[7] ^= 0x04;
        assert_ne!(before, crc32c(&data));
    }

    #[test]
    fn hardware_and_portable_paths_agree_on_every_length() {
        let data: Vec<u8> = (0..4200u32).map(|i| (i * 31 + i / 7) as u8).collect();
        for len in (0..64).chain([4095, 4096, 4097, 4200]) {
            let bytes = &data[..len];
            assert_eq!(crc32c(bytes), !update_portable(!0, bytes), "length {len}");
        }
    }
}
