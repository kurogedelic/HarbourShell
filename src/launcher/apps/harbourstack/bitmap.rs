//! HyperCard pictures: the `BMAP` block holds a card's or background's picture as two layers, an
//! image and a mask, each compressed with Bill Atkinson's "WOBA" scheme (see StackFormat.md,
//! "Decompress a bitmap image"). A pixel is black where the image is 1, else white where the mask
//! is 1, else transparent.

type R<T> = Result<T, String>;

/// A decoded picture, in card coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    rb: usize,
    ink: Vec<u8>,
    mask: Vec<u8>,
}

impl Bitmap {
    /// 0 transparent, 1 white, 2 black.
    pub fn px(&self, x: usize, y: usize) -> u8 {
        if x >= self.w || y >= self.h {
            return 0;
        }
        let (i, bit) = (y * self.rb + x / 8, 0x80u8 >> (x % 8));
        if self.ink[i] & bit != 0 {
            2
        } else if self.mask[i] & bit != 0 {
            1
        } else {
            0
        }
    }

    /// Runs of equal non-transparent pixels on row `y` between `x0` and `x1`: (x, length, black).
    pub fn runs(&self, y: usize, x0: usize, x1: usize) -> Vec<(usize, usize, bool)> {
        let mut v: Vec<(usize, usize, bool)> = Vec::new();
        for x in x0..x1.min(self.w) {
            let p = self.px(x, y);
            if p == 0 {
                continue;
            }
            let black = p == 2;
            match v.last_mut() {
                Some((s, l, b)) if *b == black && *s + *l == x => *l += 1,
                _ => v.push((x, 1, black)),
            }
        }
        v
    }
}

fn u16_at(b: &[u8], o: usize) -> R<usize> {
    match b.get(o..o + 2) {
        Some(s) => Ok(u16::from_be_bytes([s[0], s[1]]) as usize),
        None => Err("the picture block ends early".into()),
    }
}

fn u32_at(b: &[u8], o: usize) -> R<usize> {
    Ok(((u16_at(b, o)? << 16) | u16_at(b, o + 2)?) as usize)
}

/// Bits shifted right by `k` across the whole row (the leftmost pixel is the top bit of byte 0).
fn shr(row: &[u8], k: usize) -> Vec<u8> {
    let (bytes, bits) = (k / 8, k % 8);
    let mut o = vec![0u8; row.len()];
    for (i, &s) in row.iter().enumerate() {
        if i + bytes < row.len() {
            o[i + bytes] |= s >> bits;
        }
        if bits > 0 && i + bytes + 1 < row.len() {
            o[i + bytes + 1] |= s << (8 - bits);
        }
    }
    o
}

/// Decompresses one layer to `rows` rows of `wb` bytes.
fn woba(data: &[u8], wb: usize, rows: usize) -> Vec<u8> {
    let mut out = vec![0u8; wb * rows];
    let mut pat = [0xAAu8, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55];
    let (mut dh, mut dv) = (0usize, 0usize);
    let (mut p, mut y, mut x) = (0usize, 0usize, 0usize);
    let mut row = vec![0u8; wb];
    let mut repeat = 1usize;
    let take = |p: &mut usize, n: usize| -> Vec<u8> {
        let end = (*p + n).min(data.len());
        let v = data[(*p).min(end)..end].to_vec();
        *p = end;
        v
    };
    // A row built from data instructions is complete: undo the horizontal / vertical filters.
    let finish = |out: &mut Vec<u8>, row: &mut Vec<u8>, y: usize, dh: usize, dv: usize| {
        let mut r = row.clone();
        if dh != 0 {
            let mut sh = row.clone();
            loop {
                sh = shr(&sh, dh);
                if sh.iter().all(|b| *b == 0) {
                    break;
                }
                for (a, b) in r.iter_mut().zip(&sh) {
                    *a ^= b;
                }
            }
        }
        if dv != 0 && y >= dv {
            for i in 0..r.len() {
                r[i] ^= out[(y - dv) * wb + i];
            }
        }
        out[y * wb..(y + 1) * wb].copy_from_slice(&r);
        row.iter_mut().for_each(|b| *b = 0);
    };
    while y < rows && p < data.len() {
        let op = data[p];
        p += 1;
        match op {
            0xA0..=0xBF => {
                repeat = (op & 0x1f) as usize;
                continue;
            }
            0x88..=0x8F => {
                (dh, dv) = match op {
                    0x88 => (16, 0),
                    0x89 => (0, 0),
                    0x8A => (0, 1),
                    0x8B => (0, 2),
                    0x8C => (1, 0),
                    0x8D => (1, 1),
                    0x8E => (2, 2),
                    _ => (8, 0),
                };
                continue;
            }
            0x80..=0x87 => {
                if x > 0 {
                    finish(&mut out, &mut row, y, dh, dv);
                    y += 1;
                    x = 0;
                }
                let n = std::mem::replace(&mut repeat, 1);
                let raw = if op == 0x80 { take(&mut p, wb) } else { vec![] };
                let fill = if op == 0x83 { take(&mut p, 1).first().copied().unwrap_or(0) } else { 0 };
                for _ in 0..n {
                    if y >= rows {
                        break;
                    }
                    let r: Vec<u8> = match op {
                        0x80 => {
                            let mut r = raw.clone();
                            r.resize(wb, 0);
                            r
                        }
                        0x81 => vec![0; wb],
                        0x82 => vec![0xFF; wb],
                        0x83 => {
                            pat[y % 8] = fill;
                            vec![fill; wb]
                        }
                        0x84 => vec![pat[y % 8]; wb],
                        0x85 => {
                            if y >= 1 { out[(y - 1) * wb..y * wb].to_vec() } else { vec![0; wb] }
                        }
                        0x86 => {
                            if y >= 2 { out[(y - 2) * wb..(y - 1) * wb].to_vec() } else { vec![0; wb] }
                        }
                        _ => vec![0; wb],
                    };
                    out[y * wb..(y + 1) * wb].copy_from_slice(&r);
                    y += 1;
                }
            }
            _ => {
                // Bytes to add to the row: zeros, data, or both.
                let bytes: Vec<u8> = match op {
                    0x00..=0x7F => {
                        let (d, z) = ((op >> 4) as usize & 7, (op & 15) as usize);
                        let mut v = vec![0u8; z];
                        v.extend(take(&mut p, d));
                        v
                    }
                    0xC0..=0xDF => take(&mut p, (op & 0x1f) as usize * 8),
                    _ => vec![0u8; (op & 0x1f) as usize * 16],
                };
                let n = std::mem::replace(&mut repeat, 1);
                'rep: for _ in 0..n {
                    for &b in &bytes {
                        if y >= rows {
                            break 'rep;
                        }
                        row[x] = b;
                        x += 1;
                        if x == wb {
                            finish(&mut out, &mut row, y, dh, dv);
                            y += 1;
                            x = 0;
                        }
                    }
                }
            }
        }
    }
    out
}

/// One layer placed in a card-sized plane. `rect` = (top, left, bottom, right).
fn plane(cw: usize, ch: usize, rb: usize, rect: [usize; 4], data: &[u8]) -> Vec<u8> {
    let mut plane = vec![0u8; rb * ch];
    let [top, left, bottom, right] = rect;
    if rect == [0; 4] && data.is_empty() || bottom <= top || right <= left {
        return plane;
    }
    if data.is_empty() {
        for y in top..bottom.min(ch) {
            for x in left..right.min(cw) {
                plane[y * rb + x / 8] |= 0x80 >> (x % 8);
            }
        }
        return plane;
    }
    let (l32, r32) = (left & !31, (right + 31) & !31);
    let (wb, rows) = ((r32 - l32) / 8, bottom - top);
    let raw = woba(data, wb, rows);
    for r in 0..rows {
        let y = top + r;
        if y >= ch {
            break;
        }
        for i in 0..wb {
            let col = l32 / 8 + i;
            if col < rb {
                plane[y * rb + col] = raw[r * wb + i];
            }
        }
    }
    plane
}

/// Decodes a `BMAP` block (the bytes of the block, from its header on).
pub fn decode(b: &[u8]) -> R<Bitmap> {
    if b.get(4..8) != Some(b"BMAP") {
        return Err("not a picture block".into());
    }
    let rect = |o: usize| -> R<[usize; 4]> { Ok([u16_at(b, o)?, u16_at(b, o + 2)?, u16_at(b, o + 4)?, u16_at(b, o + 6)?]) };
    let (card, mask_r, image_r) = (rect(0x18)?, rect(0x20)?, rect(0x28)?);
    let (ms, is) = (u32_at(b, 0x38)?, u32_at(b, 0x3c)?);
    let mask_d = b.get(0x40..0x40 + ms).ok_or("the mask data runs past the block")?;
    let image_d = b.get(0x40 + ms..0x40 + ms + is).ok_or("the image data runs past the block")?;
    let (w, h) = (card[3].saturating_sub(card[1]), card[2].saturating_sub(card[0]));
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err("the picture has a wrong size".into());
    }
    let rb = (w + 31) / 32 * 4;
    Ok(Bitmap { w, h, rb, mask: plane(w, h, rb, mask_r, mask_d), ink: plane(w, h, rb, image_r, image_d) })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Encoder for the tests: every row as raw data, preceded by the filter set-up.
    pub fn raw_rows(rows: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![];
        for r in rows {
            v.push(0x80);
            v.extend(r);
        }
        v
    }

    /// A `BMAP` block for a `w` x `h` card with the given layers (already compressed).
    pub fn block(w: usize, h: usize, mask: Option<(&[usize; 4], &[u8])>, image: Option<(&[usize; 4], &[u8])>) -> Vec<u8> {
        let mut b = vec![0u8; 0x40];
        b[4..8].copy_from_slice(b"BMAP");
        let put = |b: &mut Vec<u8>, o: usize, r: &[usize; 4]| {
            for (i, v) in r.iter().enumerate() {
                b[o + i * 2..o + i * 2 + 2].copy_from_slice(&(*v as u16).to_be_bytes());
            }
        };
        put(&mut b, 0x18, &[0, 0, h, w]);
        let empty: (&[usize; 4], &[u8]) = (&[0; 4], &[]);
        let (mr, md) = mask.unwrap_or(empty);
        let (ir, id) = image.unwrap_or(empty);
        put(&mut b, 0x20, mr);
        put(&mut b, 0x28, ir);
        b[0x38..0x3c].copy_from_slice(&(md.len() as u32).to_be_bytes());
        b[0x3c..0x40].copy_from_slice(&(id.len() as u32).to_be_bytes());
        b.extend(md);
        b.extend(id);
        b
    }

    #[test]
    fn raw_rows_and_simple_row_ops() {
        // 32 pixels wide = 4 bytes per row.
        let mut d = raw_rows(&[vec![0xF0, 0, 0, 0x0F]]);
        d.push(0x81); // white row
        d.push(0x82); // black row
        d.extend([0x83, 0x3C]); // repeated byte
        d.push(0x85); // copy previous
        let r = woba(&d, 4, 5);
        assert_eq!(&r[0..4], &[0xF0, 0, 0, 0x0F]);
        assert_eq!(&r[4..8], &[0; 4]);
        assert_eq!(&r[8..12], &[0xFF; 4]);
        assert_eq!(&r[12..16], &[0x3C; 4]);
        assert_eq!(&r[16..20], &[0x3C; 4]);
    }

    #[test]
    fn dz_instructions_and_the_big_data_and_zero_runs() {
        // 8-byte rows. 0x12 = 2 zeros then 1 data byte; 0x14 = 4 zeros then 1 data byte
        // (so row 0 = 00 00 AB 00 00 00 00 01); 0xC1 = 8 data bytes; 0xE1 = 16 zero bytes.
        let d = [0x12, 0xAB, 0x14, 0x01, 0xC1, 1, 2, 3, 4, 5, 6, 7, 8, 0xE1];
        let r = woba(&d, 8, 4);
        assert_eq!(&r[0..8], &[0, 0, 0xAB, 0, 0, 0, 0, 1]);
        assert_eq!(&r[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&r[16..32], &[0; 16], "two zero rows");
    }

    #[test]
    fn repeat_prefix_runs_the_next_instruction_n_times() {
        let r = woba(&[0xA2, 0x81, 0x82][..], 4, 4);
        assert_eq!(&r[0..8], &[0; 8], "two white rows");
        assert_eq!(&r[8..12], &[0xFF; 4], "then one black");
    }

    #[test]
    fn horizontal_and_vertical_filters_are_undone() {
        // dh = 1: the row is stored as r ^ (r >> 1); decoding must give r back.
        let r: [u8; 4] = [0b1111_0000, 0, 0b0000_0011, 0];
        let s = shr(&r, 1);
        let d: Vec<u8> = r.iter().zip(&s).map(|(a, b)| a ^ b).collect();
        // 0x8C sets dh = 1; 0x40 = 4 data bytes after no zeros.
        let mut data = vec![0x8C, 0x40];
        data.extend(&d);
        assert_eq!(&woba(&data, 4, 1)[..], &r[..]);
        // dv = 1: the second row is stored as row ^ the row above it.
        let r2: [u8; 4] = [0b1010_1010, 0xFF, 0, 0x0F];
        let x: Vec<u8> = r.iter().zip(&r2).map(|(a, b)| a ^ b).collect();
        let mut data = vec![0x80];
        data.extend(r);
        data.extend([0x8A, 0x40]);
        data.extend(&x);
        assert_eq!(&woba(&data, 4, 2)[4..8], &r2[..]);
    }

    #[test]
    fn image_over_mask_over_nothing() {
        // 32 x 2 card. Mask: a rectangle with no data (all ones). Image: row 0 = left half black.
        let image = raw_rows(&[vec![0xFF, 0xFF, 0, 0], vec![0, 0, 0, 0]]);
        let b = block(32, 2, Some((&[0, 0, 2, 32], &[])), Some((&[0, 0, 2, 32], &image)));
        let bm = decode(&b).unwrap();
        assert_eq!(bm.px(0, 0), 2);
        assert_eq!(bm.px(15, 0), 2);
        assert_eq!(bm.px(16, 0), 1, "mask shows white where the image is clear");
        assert_eq!(bm.px(0, 1), 1);
        assert_eq!(bm.runs(0, 0, 32), vec![(0, 16, true), (16, 16, false)]);
        // No mask and no image: transparent everywhere.
        assert_eq!(decode(&block(32, 2, None, None)).unwrap().px(3, 1), 0);
    }

    #[test]
    fn rects_are_rounded_out_to_32_pixels_and_bad_data_is_an_error() {
        // The image rect starts at x=40: its data covers x 32..64 of a 64-wide card.
        let image = raw_rows(&[vec![0x80, 0, 0, 0]]);
        let b = block(64, 1, None, Some((&[0, 40, 1, 60], &image)));
        let bm = decode(&b).unwrap();
        assert_eq!(bm.px(32, 0), 2);
        assert_eq!(bm.px(33, 0), 0);
        assert!(decode(&b[..0x30]).is_err());
        assert!(decode(&[0u8; 80]).is_err());
        // Truncated data does not panic.
        for cut in 0x40..b.len() {
            let _ = decode(&b[..cut]);
        }
    }
}
