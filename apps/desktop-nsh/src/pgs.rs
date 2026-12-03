//! Blu-ray SUP display sets. Compressed object data is shared across palette
//! changes. Only the currently displayed composition allocates an RGBA plane.
use std::{collections::HashMap, sync::Arc};
type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "PGS 字幕数据不完整或越界";
pub const LIMIT: usize = 64 * 1024 * 1024;
fn byte(b: &[u8], i: usize) -> Result<u8> {
    b.get(i).copied().ok_or(INVALID)
}
fn word(b: &[u8], i: usize) -> Result<usize> {
    Ok(u16::from_be_bytes([byte(b, i)?, byte(b, i + 1)?]) as usize)
}
fn allowed(w: usize, h: usize) -> bool {
    w > 0 && h > 0 && w <= 4096 && h <= 2160
}
#[derive(Debug, PartialEq, Clone)]
struct Object {
    w: usize,
    h: usize,
    rle: Vec<u8>,
    expected: usize,
}
#[derive(Debug, PartialEq)]
struct Piece {
    x: usize,
    y: usize,
    crop: Option<[usize; 4]>,
    object: Arc<Object>,
}
#[derive(Debug, PartialEq)]
struct Frame {
    ms: u64,
    w: usize,
    h: usize,
    palette: Arc<[[u8; 4]; 256]>,
    pieces: Vec<Piece>,
}
#[derive(Debug, PartialEq)]
pub struct Track {
    frames: Vec<Frame>,
}
#[derive(Default)]
struct Display {
    ms: u64,
    w: usize,
    h: usize,
    palette: u8,
    parts: Vec<(usize, usize, usize, Option<[usize; 4]>)>,
}
fn color(y: u8, cr: u8, cb: u8, a: u8, hd: bool) -> [u8; 4] {
    let l = 1.16438 * (y as f64 - 16.);
    let u = cb as f64 - 128.;
    let v = cr as f64 - 128.;
    let (rv, gu, gv, bu) = if hd {
        (1.79274, 0.21325, 0.53291, 2.1124)
    } else {
        (1.59603, 0.39176, 0.81297, 2.01723)
    };
    let channel = |v: f64| v.round().clamp(0., 255.) as u8;
    [
        channel(l + rv * v),
        channel(l - gu * u - gv * v),
        channel(l + bu * u),
        a,
    ]
}
impl Track {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > LIMIT {
            return Err("PGS 文件超过 64 MiB");
        }
        let mut frames = Vec::new();
        let mut objects = HashMap::<usize, Arc<Object>>::new();
        let mut palettes = HashMap::<u8, Arc<[[u8; 4]; 256]>>::new();
        let mut disp = Display::default();
        let mut cursor = 0;
        let mut last_pts = 0u32;
        let mut epoch = 0u64;
        while cursor < bytes.len() {
            let head = bytes.get(cursor..cursor + 13).ok_or(INVALID)?;
            if &head[..2] != b"PG" {
                return Err(INVALID);
            }
            let pts = u32::from_be_bytes(head[2..6].try_into().unwrap());
            if last_pts > pts && last_pts - pts > u32::MAX / 2 {
                epoch += 1u64 << 32
            }
            last_pts = pts;
            let len = word(head, 11)?;
            cursor += 13;
            let b = bytes.get(cursor..cursor + len).ok_or(INVALID)?;
            cursor += len;
            match head[10] {
                0x16 => {
                    let (w, h) = (word(b, 0)?, word(b, 2)?);
                    if !allowed(w, h) {
                        return Err("PGS 画布尺寸超出支持范围");
                    }
                    if byte(b, 7)? & 0x80 != 0 {
                        objects.clear();
                        palettes.clear();
                    }
                    disp = Display {
                        ms: (epoch + u64::from(pts)) / 90,
                        w,
                        h,
                        palette: byte(b, 9)?,
                        parts: vec![],
                    };
                    let count = byte(b, 10)? as usize;
                    let mut i = 11;
                    for _ in 0..count {
                        let id = word(b, i)?;
                        let flags = byte(b, i + 3)?;
                        let x = word(b, i + 4)?;
                        let y = word(b, i + 6)?;
                        i += 8;
                        let crop = if flags & 0x80 != 0 {
                            let r = [
                                word(b, i)?,
                                word(b, i + 2)?,
                                word(b, i + 4)?,
                                word(b, i + 6)?,
                            ];
                            i += 8;
                            Some(r)
                        } else {
                            None
                        };
                        disp.parts.push((id, x, y, crop));
                    }
                }
                0x14 => {
                    let id = byte(b, 0)?;
                    if b.len() < 2 || !(b.len() - 2).is_multiple_of(5) {
                        return Err(INVALID);
                    }
                    let palette = Arc::make_mut(
                        palettes
                            .entry(id)
                            .or_insert_with(|| Arc::new([[0; 4]; 256])),
                    );
                    for v in b[2..].as_chunks::<5>().0 {
                        palette[v[0] as usize] = color(v[1], v[2], v[3], v[4], disp.h > 576);
                    }
                }
                0x15 => {
                    let id = word(b, 0)?;
                    let flag = byte(b, 3)?;
                    let start = if flag & 0x80 != 0 {
                        let expected = ((byte(b, 4)? as usize) << 16) | word(b, 5)?;
                        let (w, h) = (word(b, 7)?, word(b, 9)?);
                        if !allowed(w, h) || expected < 4 {
                            return Err(INVALID);
                        }
                        objects.insert(
                            id,
                            Arc::new(Object {
                                w,
                                h,
                                rle: vec![],
                                expected: expected - 4,
                            }),
                        );
                        11
                    } else {
                        4
                    };
                    let obj = Arc::make_mut(objects.get_mut(&id).ok_or(INVALID)?);
                    obj.rle.extend_from_slice(b.get(start..).ok_or(INVALID)?);
                    if obj.rle.len() > obj.expected
                        || (flag & 0x40 != 0 && obj.rle.len() != obj.expected)
                    {
                        return Err(INVALID);
                    }
                }
                0x80 => {
                    if !allowed(disp.w, disp.h) {
                        return Err(INVALID);
                    }
                    let mut parts = vec![];
                    for &(id, x, y, crop) in &disp.parts {
                        let obj = objects
                            .get(&id)
                            .filter(|o| o.expected == o.rle.len())
                            .ok_or(INVALID)?;
                        parts.push(Piece {
                            x,
                            y,
                            crop,
                            object: obj.clone(),
                        });
                    }
                    let palette = match palettes.get(&disp.palette) {
                        Some(p) => p.clone(),
                        None if parts.is_empty() => Arc::new([[0; 4]; 256]),
                        None => return Err(INVALID),
                    };
                    frames.push(Frame {
                        ms: disp.ms,
                        w: disp.w,
                        h: disp.h,
                        palette,
                        pieces: parts,
                    });
                    if frames.len() > 100_000 {
                        return Err("PGS 显示集过多");
                    }
                }
                _ => {}
            }
        }
        if frames.iter().all(|f| f.pieces.is_empty()) {
            return Err("PGS 没有可显示的位图");
        }
        frames.sort_by_key(|f| f.ms);
        Ok(Self { frames })
    }
    pub fn index(&self, seconds: f64) -> Option<usize> {
        let i = self
            .frames
            .partition_point(|f| f.ms <= (seconds.max(0.) * 1000.) as u64)
            .checked_sub(1)?;
        (!self.frames[i].pieces.is_empty()).then_some(i)
    }
    pub fn render(&self, index: usize) -> Result<(u32, u32, Vec<u8>)> {
        let frame = self.frames.get(index).ok_or(INVALID)?;
        let mut rgba = vec![0; frame.w * frame.h * 4];
        for p in &frame.pieces {
            let o = &p.object;
            let b = &o.rle;
            let mut i = 0;
            let mut x = 0;
            let mut y = 0;
            let [left, top, width, height] = p.crop.unwrap_or([0, 0, o.w, o.h]);
            if left + width > o.w || top + height > o.h {
                return Err(INVALID);
            }
            while i < b.len() {
                let a = byte(b, i)?;
                i += 1;
                let (n, id) = if a != 0 {
                    (1, a)
                } else {
                    let flags = byte(b, i)?;
                    i += 1;
                    if flags == 0 {
                        x = 0;
                        y += 1;
                        continue;
                    }
                    let mut n = (flags & 63) as usize;
                    if flags & 64 != 0 {
                        n = (n << 8) | byte(b, i)? as usize;
                        i += 1;
                    }
                    let color = if flags & 128 != 0 {
                        let c = byte(b, i)?;
                        i += 1;
                        c
                    } else {
                        0
                    };
                    (n, color)
                };
                if x + n > o.w || y >= o.h {
                    return Err(INVALID);
                }
                let color = &frame.palette[id as usize];
                if color[3] > 0 && (top..top + height).contains(&y) && p.y + y - top < frame.h {
                    for column in x.max(left)..(x + n).min(left + width) {
                        let xx = p.x + column - left;
                        if xx >= frame.w {
                            break;
                        }
                        let at = ((p.y + y - top) * frame.w + xx) * 4;
                        rgba[at..at + 4].copy_from_slice(color);
                    }
                }
                x += n;
            }
        }
        Ok((frame.w as u32, frame.h as u32, rgba))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn packet(pts: u32, k: u8, b: &[u8]) -> Vec<u8> {
        let mut v = b"PG".to_vec();
        v.extend(pts.to_be_bytes());
        v.extend([0; 4]);
        v.push(k);
        v.extend((b.len() as u16).to_be_bytes());
        v.extend(b);
        v
    }
    #[test]
    fn bitmap_keeps_coordinates_palette_and_clear_time() {
        let pcs = [0, 4, 0, 2, 0, 0, 1, 128, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 1];
        let bytes = [
            packet(90000, 0x16, &pcs),
            packet(90000, 0x14, &[0, 0, 1, 235, 128, 128, 255]),
            packet(
                90000,
                0x15,
                &[0, 1, 0, 192, 0, 0, 8, 0, 2, 0, 1, 1, 1, 0, 0],
            ),
            packet(90000, 0x80, &[]),
            packet(180000, 0x16, &[0, 4, 0, 2, 0, 0, 2, 0, 0, 0, 0]),
            packet(180000, 0x80, &[]),
        ]
        .concat();
        let tr = Track::parse(&bytes).unwrap();
        assert_eq!(tr.index(0.9), None);
        assert_eq!(tr.index(1.5), Some(0));
        assert_eq!(tr.index(2.0), None);
        let (_, _, rgba) = tr.render(0).unwrap();
        assert_eq!(&rgba[20..28], &[255; 8]);
        assert_eq!(&rgba[0..4], &[0; 4]);
        assert!(Track::parse(&bytes[..18]).is_err());
    }
}
