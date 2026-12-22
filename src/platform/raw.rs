//! The kernel's evdev formats. Both depend on the width of a C `long`, so a 32-bit userspace
//! reads other sizes than a 64-bit one.

use std::mem::size_of;

/// `struct input_event`: two longs of time, u16 type, u16 code, i32 value (24 bytes on 64-bit,
/// 16 on 32-bit, also where `time_t` is 64-bit).
pub const EVENT_SIZE: usize = event_size(size_of::<libc::c_ulong>());

const fn event_size(long: usize) -> usize {
    2 * long + 8
}

/// Type, code and value of one event of [`EVENT_SIZE`] bytes (the last 8, after the time).
pub fn parse_event(ev: &[u8]) -> (u16, u16, i32) {
    let e = &ev[ev.len() - 8..];
    (u16::from_ne_bytes([e[0], e[1]]), u16::from_ne_bytes([e[2], e[3]]), i32::from_ne_bytes([e[4], e[5], e[6], e[7]]))
}

/// Is `bit` set in a sysfs `capabilities/*` mask: hex words, most significant first, each
/// `word_bits` wide (a C long: [`libc::c_ulong::BITS`] here).
pub fn has_bit(caps: &str, bit: u16, word_bits: u32) -> bool {
    let (word, off) = (bit as usize / word_bits as usize, u32::from(bit) % word_bits);
    caps.split_whitespace()
        .rev()
        .nth(word)
        .and_then(|w| u64::from_str_radix(w, 16).ok())
        .is_some_and(|w| w & (1u64 << off) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_is_16_bytes_on_32_bit_and_24_on_64_bit() {
        assert_eq!(event_size(4), 16);
        assert_eq!(event_size(8), 24);
        for size in [16, 24] {
            let mut ev = vec![0xffu8; size - 8];
            ev.extend_from_slice(&1u16.to_ne_bytes());
            ev.extend_from_slice(&0x130u16.to_ne_bytes());
            ev.extend_from_slice(&(-1i32).to_ne_bytes());
            assert_eq!(parse_event(&ev), (1, 0x130, -1));
        }
    }

    #[test]
    fn capability_words_of_either_width() {
        // BTN_SOUTH = bit 304: word 4 of 64 bits (bit 48), word 9 of 32 bits (bit 16).
        assert!(has_bit("1000000000000 0 0 0 0", 0x130, 64));
        assert!(has_bit("10000 0 0 0 0 0 0 0 0 0", 0x130, 32));
        // BTN_LEFT = bit 272: word 8 of 32 bits (bit 16).
        assert!(has_bit("10000 0 0 0 0 0 0 0 0", 0x110, 32));
        assert!(!has_bit("10000 0 0 0 0 0 0 0 0", 0x130, 32), "a mouse is not a pad");
        assert!(!has_bit("70000 0 0 0 0", 0x110, 32), "too few words");
        assert!(!has_bit("", 0x110, 32));
    }
}
