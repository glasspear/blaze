//! Standard FIT 16-bit CRC (nibble table).

const CRC_TABLE: [u16; 16] = [
    0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401,
    0xA001, 0x6C00, 0x7800, 0xB401, 0x5000, 0x9C01, 0x8801, 0x4400,
];

pub fn fit_crc_byte(mut crc: u16, byte: u8) -> u16 {
    let mut tmp = CRC_TABLE[(crc & 0x0F) as usize];
    crc = (crc >> 4) & 0x0FFF;
    crc = crc ^ tmp ^ CRC_TABLE[(byte & 0x0F) as usize];

    tmp = CRC_TABLE[(crc & 0x0F) as usize];
    crc = (crc >> 4) & 0x0FFF;
    crc = crc ^ tmp ^ CRC_TABLE[((byte >> 4) & 0x0F) as usize];

    crc
}

pub fn fit_crc_update(mut crc: u16, data: &[u8]) -> u16 {
    for &b in data {
        crc = fit_crc_byte(crc, b);
    }
    crc
}

pub fn fit_crc(data: &[u8]) -> u16 {
    fit_crc_update(0, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_empty_is_zero() {
        assert_eq!(fit_crc(&[]), 0);
    }

    #[test]
    fn crc_known_fit_header_signature() {
        let header: [u8; 12] = [
            14, 0x20, 0x54, 0x08, 0, 0, 0, 0, b'.', b'F', b'I', b'T',
        ];
        let c = fit_crc(&header);
        assert_ne!(c, 0);
        // Updating with CRC bytes appended (little-endian) yields 0.
        let mut full = header.to_vec();
        full.extend_from_slice(&c.to_le_bytes());
        assert_eq!(fit_crc(&full), 0);
    }
}
