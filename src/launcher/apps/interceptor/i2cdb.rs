//! Who may answer at an I2C address: `assets/data/i2c.tsv` (address, name, M5 Unit or chip, what
//! it reads), every candidate of an address, M5 Units first (they are what a Cardputer user plugs
//! into Grove). And the one reader that gives real values instead of a raw byte: the SHT3x / SHT4x
//! temperature of the ENV Units.

use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq)]
pub struct I2cEntry {
    pub addr: u8,
    pub name: String,
    /// An M5Stack Unit (plugged into Grove) rather than a bare chip.
    pub unit: bool,
    /// What it measures ("temperature, humidity"), or empty.
    pub reads: String,
}

pub fn parse(text: &str) -> Vec<I2cEntry> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Some(I2cEntry {
                addr: u8::from_str_radix(f.first()?.trim(), 16).ok()?,
                name: f.get(1)?.trim().to_string(),
                unit: f.get(2).map_or(false, |k| k.trim() == "M5"),
                reads: f.get(3).map_or(String::new(), |r| r.trim().to_string()),
            })
        })
        .collect()
}

static TABLE: OnceLock<Vec<I2cEntry>> = OnceLock::new();

fn table() -> &'static [I2cEntry] {
    TABLE.get_or_init(|| parse(&std::fs::read_to_string("assets/data/i2c.tsv").unwrap_or_default()))
}

/// Every candidate of `addr`, M5 Units first, in the file's order otherwise.
pub fn candidates(addr: u8) -> Vec<&'static I2cEntry> {
    let mut v: Vec<&I2cEntry> = table().iter().filter(|e| e.addr == addr).collect();
    v.sort_by_key(|e| !e.unit);
    v
}

/// The row text of an address: the first candidate, and how many more there are.
pub fn summary(addr: u8) -> Option<String> {
    let c = candidates(addr);
    let first = c.first()?;
    Some(if c.len() > 1 { format!("{}  +{}", first.name, c.len() - 1) } else { first.name.clone() })
}

/// Sensirion's CRC-8 (polynomial 0x31, start 0xFF) of a 2-byte word.
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc: u8 = 0xFF;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { crc << 1 ^ 0x31 } else { crc << 1 };
        }
    }
    crc
}

/// Temperature (°C) and humidity (%) from the 6 bytes an SHT3x / SHT4x answers (T, CRC, RH, CRC);
/// None when a CRC is wrong. `sht4` picks the humidity formula.
pub fn sht_values(b: &[u8], sht4: bool) -> Option<(f32, f32)> {
    if b.len() < 6 || crc8(&b[0..2]) != b[2] || crc8(&b[3..5]) != b[5] {
        return None;
    }
    let t = u16::from_be_bytes([b[0], b[1]]) as f32;
    let h = u16::from_be_bytes([b[3], b[4]]) as f32;
    let temp = -45.0 + 175.0 * t / 65535.0;
    let rh = if sht4 { -6.0 + 125.0 * h / 65535.0 } else { 100.0 * h / 65535.0 };
    Some(((temp * 100.0).round() / 100.0, rh.clamp(0.0, 100.0)))
}

/// A chip Harbour reads real values from, by its usual address (the table may list other parts
/// at the same address; the reader checks what answers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// SHT3x / SHT4x: temperature (°C).
    Sht,
    /// SCD40 / SCD41 (CO2 Unit): CO2 (ppm).
    Scd4x,
    /// BMP280 / BME280 (ENV II / IV, BPS Unit): pressure (hPa).
    Bmp280,
}

impl Chip {
    pub fn at(addr: u8) -> Option<Chip> {
        match addr {
            0x44 | 0x45 => Some(Chip::Sht),
            0x62 => Some(Chip::Scd4x),
            0x76 | 0x77 => Some(Chip::Bmp280),
            _ => None,
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Chip::Sht => "C",
            Chip::Scd4x => "ppm",
            Chip::Bmp280 => "hPa",
        }
    }

    /// What the source list calls it ("SHT temperature").
    pub fn label(self) -> &'static str {
        match self {
            Chip::Sht => "SHT temperature",
            Chip::Scd4x => "SCD4x CO2",
            Chip::Bmp280 => "BMP280 pressure",
        }
    }
}

/// CO2 (ppm), temperature (°C) and humidity (%) from the 9 bytes an SCD4x answers to "read
/// measurement" (three words, each with Sensirion's CRC); None when a CRC is wrong or no
/// measurement is there yet (CO2 0).
pub fn scd4x_values(b: &[u8]) -> Option<(u16, f32, f32)> {
    if b.len() < 9 || (0..3).any(|i| crc8(&b[i * 3..i * 3 + 2]) != b[i * 3 + 2]) {
        return None;
    }
    let w = |i: usize| u16::from_be_bytes([b[i * 3], b[i * 3 + 1]]);
    let co2 = w(0);
    (co2 != 0).then(|| (co2, -45.0 + 175.0 * w(1) as f32 / 65535.0, 100.0 * w(2) as f32 / 65535.0))
}

/// The BMP280 / BME280 calibration words (24 bytes from register 0x88, little endian).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BmpCal {
    pub t: [f64; 3],
    pub p: [f64; 9],
}

pub fn bmp_cal(b: &[u8]) -> Option<BmpCal> {
    if b.len() < 24 {
        return None;
    }
    let u = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as f64;
    let s = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]) as f64;
    Some(BmpCal { t: [u(0), s(2), s(4)], p: [u(6), s(8), s(10), s(12), s(14), s(16), s(18), s(20), s(22)] })
}

/// Temperature (°C) and pressure (Pa) from the raw readings, by the datasheet's floating point
/// compensation (BMP280 datasheet 3.11.3 / 8.1). None when the numbers cannot be (P1 = 0).
pub fn bmp_compensate(c: &BmpCal, adc_t: i32, adc_p: i32) -> Option<(f64, f64)> {
    let (t1, t2, t3) = (c.t[0], c.t[1], c.t[2]);
    let at = adc_t as f64;
    let var1 = (at / 16384.0 - t1 / 1024.0) * t2;
    let var2 = (at / 131072.0 - t1 / 8192.0) * (at / 131072.0 - t1 / 8192.0) * t3;
    let t_fine = var1 + var2;
    let temp = t_fine / 5120.0;
    let p = &c.p;
    let mut v1 = t_fine / 2.0 - 64000.0;
    let mut v2 = v1 * v1 * p[5] / 32768.0;
    v2 += v1 * p[4] * 2.0;
    v2 = v2 / 4.0 + p[3] * 65536.0;
    v1 = (p[2] * v1 * v1 / 524288.0 + p[1] * v1) / 524288.0;
    v1 = (1.0 + v1 / 32768.0) * p[0];
    if v1 == 0.0 {
        return None;
    }
    let mut pr = 1048576.0 - adc_p as f64;
    pr = (pr - v2 / 4096.0) * 6250.0 / v1;
    let w1 = p[8] * pr * pr / 2147483648.0;
    let w2 = pr * p[7] / 32768.0;
    pr += (w1 + w2 + p[6]) / 16.0;
    Some((temp, pr))
}

/// The two 20-bit raw readings from the 6 bytes at register 0xF7 (pressure, then temperature).
pub fn bmp_raw(b: &[u8]) -> Option<(i32, i32)> {
    if b.len() < 6 {
        return None;
    }
    let v = |i: usize| ((b[i] as i32) << 12) | ((b[i + 1] as i32) << 4) | ((b[i + 2] as i32) >> 4);
    Some((v(3), v(0)))
}

/// `i2ctransfer` prints the bytes it read as `0x12 0x34 ...`.
pub fn parse_bytes(text: &str) -> Vec<u8> {
    text.split_whitespace().filter_map(|t| u8::from_str_radix(t.trim_start_matches("0x"), 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads_and_m5_units_come_first() {
        let t = parse("# c\n44\tSHT3x\tchip\ttemperature\n44\tENV III Unit\tM5\ttemperature, humidity\n3C\tOLED\tchip\nzz\tbad\tchip\n");
        assert_eq!(t.len(), 3);
        assert_eq!(t[2], I2cEntry { addr: 0x3C, name: "OLED".into(), unit: false, reads: String::new() });
        let shipped = parse(&std::fs::read_to_string("assets/data/i2c.tsv").unwrap());
        assert!(shipped.len() > 60);
        let c = candidates(0x44);
        assert!(c[0].unit && c[0].name.starts_with("ENV"), "{c:?}");
        assert_eq!(summary(0x44).unwrap(), format!("{}  +{}", c[0].name, c.len() - 1));
        assert_eq!(summary(0x02), None);
    }

    #[test]
    fn scd4x_words_and_their_crcs() {
        let word = |v: u16| {
            let b = v.to_be_bytes();
            [b[0], b[1], crc8(&b)]
        };
        let mut b = Vec::new();
        for v in [612u16, 0x6666, 0x8000] {
            b.extend(word(v));
        }
        let (co2, t, rh) = scd4x_values(&b).unwrap();
        assert_eq!(co2, 612);
        assert!((t - 25.0).abs() < 0.1 && (rh - 50.0).abs() < 0.1, "{t} {rh}");
        b[8] ^= 1;
        assert_eq!(scd4x_values(&b), None, "a wrong CRC");
        let mut none = Vec::new();
        for v in [0u16, 0x6666, 0x8000] {
            none.extend(word(v));
        }
        assert_eq!(scd4x_values(&none), None, "no measurement yet");
    }

    #[test]
    fn bmp280_compensation_matches_the_datasheet_example() {
        // BMP280 datasheet, 3.12 "Computation formulae ... example": dig_T1..dig_P9 and the raw
        // readings give 25.08 °C and 100653.27 Pa with the floating point formulae.
        let words: [i32; 12] = [27504, 26435, -1000, 36477, -10685, 3024, 2855, 140, -7, 15500, -14600, 6000];
        let mut cal = Vec::new();
        for (i, w) in words.iter().enumerate() {
            let v = if i == 0 || i == 3 { (*w as u16).to_le_bytes() } else { (*w as i16).to_le_bytes() };
            cal.extend(v);
        }
        let c = bmp_cal(&cal).unwrap();
        let (t, p) = bmp_compensate(&c, 519888, 415148).unwrap();
        assert!((t - 25.08).abs() < 0.01, "{t}");
        assert!((p - 100653.27).abs() < 0.5, "{p}");
        // The raw bytes: pressure first, then temperature, 20 bits each.
        let raw = [0x65, 0x5A, 0xC0, 0x7E, 0xED, 0x00];
        assert_eq!(bmp_raw(&raw), Some((519888, 415148)));
        assert_eq!(Chip::at(0x62), Some(Chip::Scd4x));
        assert_eq!(Chip::at(0x77).map(Chip::unit), Some("hPa"));
        assert_eq!(Chip::at(0x3C), None);
    }

    #[test]
    fn sht_values_check_the_crc() {
        // Sensirion's datasheet example: 0xBEEF has CRC 0x92.
        assert_eq!(crc8(&[0xBE, 0xEF]), 0x92);
        let t = [0x66, 0x66];
        let h = [0x80, 0x00];
        let b = [t[0], t[1], crc8(&t), h[0], h[1], crc8(&h)];
        let (temp, rh) = sht_values(&b, false).unwrap();
        assert!((temp - 25.0).abs() < 0.1, "{temp}");
        assert!((rh - 50.0).abs() < 0.1, "{rh}");
        let mut bad = b;
        bad[2] ^= 1;
        assert_eq!(sht_values(&bad, false), None);
        assert_eq!(parse_bytes("0x66 0x66 0x00\n"), vec![0x66, 0x66, 0x00]);
    }
}
