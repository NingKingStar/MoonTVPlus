use std::{fs::File, io::Read, path::Path};

const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, PartialEq)]
struct Cue {
    start: u64,
    end: u64,
    text: String,
    max_end: u64,
}

#[derive(Debug, PartialEq)]
pub struct Track {
    pub name: String,
    cues: Vec<Cue>,
    pub bitmap: Option<crate::pgs::Track>,
    pub styled: Option<crate::ass::Worker>,
}

impl Track {
    pub fn load(path: &Path) -> Result<Self, &'static str> {
        let styled = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("ass") || s.eq_ignore_ascii_case("ssa"));
        let bitmap = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("sup") || e.eq_ignore_ascii_case("pgs"));
        let is_vtt = match path.extension().and_then(|s| s.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("vtt") => true,
            Some(ext) if ext.eq_ignore_ascii_case("srt") => false,
            _ if bitmap || styled => false,
            _ => return Err("请选择 SRT、VTT 或 PGS 字幕文件"),
        };
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| {
                file.take((if bitmap { crate::pgs::LIMIT } else { MAX_BYTES }) as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "无法读取字幕文件")?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if styled {
            return Self::from_ass(name, &bytes);
        }
        if bitmap {
            return Self::from_pgs(name, &bytes);
        }
        Self::from_bytes(name, &bytes, is_vtt)
    }

    pub fn from_source(
        source: &crate::model::SubtitleSource,
        url: &str,
    ) -> Result<Self, &'static str> {
        let response = crate::api_transport::proxy_agent_builder(url)
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .get(url)
            .call()
            .map_err(|_| "来源字幕下载失败，可重试")?;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(
                (if source.bitmap {
                    crate::pgs::LIMIT
                } else {
                    MAX_BYTES
                }) as u64
                    + 1,
            )
            .read_to_end(&mut bytes)
            .map_err(|_| "来源字幕读取中断")?;
        if source.styled {
            return Self::from_ass(source.label.clone(), &bytes);
        }
        if source.bitmap {
            return Self::from_pgs(source.label.clone(), &bytes);
        }
        Self::from_bytes(source.label.clone(), &bytes, source.vtt)
    }

    pub(crate) fn from_ass(name: String, bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_BYTES {
            return Err("ASS 字幕超过 2 MiB");
        }
        let worker = crate::ass::Worker::new(decode(bytes)?.into_bytes())?;
        Ok(Self {
            name,
            cues: vec![],
            bitmap: None,
            styled: Some(worker),
        })
    }
    pub(crate) fn from_pgs(name: String, data: &[u8]) -> Result<Self, &'static str> {
        let track = crate::pgs::Track::parse(data)?;
        Ok(Self {
            name,
            cues: vec![],
            bitmap: Some(track),
            styled: None,
        })
    }
    pub(crate) fn from_bytes(
        name: String,
        bytes: &[u8],
        is_vtt: bool,
    ) -> Result<Self, &'static str> {
        if bytes.len() > MAX_BYTES {
            return Err("字幕文件超过 2 MB");
        }
        let cues = parse(&decode(bytes)?, is_vtt)?;
        Ok(Self {
            name,
            cues,
            bitmap: None,
            styled: None,
        })
    }

    pub fn at(&self, seconds: f64) -> String {
        if !seconds.is_finite() || seconds < 0.0 {
            return String::new();
        }
        let time = (seconds * 1000.0) as u64;
        let end = self.cues.partition_point(|cue| cue.start <= time);
        let mut lines = self.cues[..end]
            .iter()
            .rev()
            .take_while(|cue| cue.max_end > time)
            .filter(|cue| cue.end > time)
            .take(4)
            .map(|cue| cue.text.as_str())
            .collect::<Vec<_>>();
        lines.reverse();
        lines.join("\n")
    }
}

fn decode(bytes: &[u8]) -> Result<String, &'static str> {
    let (encoding, content) =
        if let Some((encoding, length)) = encoding_rs::Encoding::for_bom(bytes) {
            (encoding, &bytes[length..])
        } else if let Ok(text) = std::str::from_utf8(bytes) {
            return Ok(text.to_owned());
        } else {
            (encoding_rs::GB18030, bytes)
        };
    encoding
        .decode_without_bom_handling_and_without_replacement(content)
        .map(|text| text.into_owned())
        .ok_or("无法识别字幕编码")
}

fn parse(text: &str, is_vtt: bool) -> Result<Vec<Cue>, &'static str> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = normalized.lines();
    if is_vtt {
        let header = lines.next().unwrap_or_default();
        if header != "WEBVTT" && !header.starts_with("WEBVTT ") && !header.starts_with("WEBVTT\t") {
            return Err("VTT 文件缺少 WEBVTT 文件头");
        }
        lines
            .by_ref()
            .take_while(|line| !line.trim().is_empty())
            .for_each(drop);
    }
    let blocks = lines.collect::<Vec<_>>();
    let mut cues = Vec::new();
    for block in blocks.split(|line| line.trim().is_empty()) {
        if block.is_empty()
            || (is_vtt
                && matches!(
                    block[0].split_whitespace().next(),
                    Some("NOTE" | "STYLE" | "REGION")
                ))
        {
            continue;
        }
        let timing = usize::from(!block[0].contains("-->"));
        let Some((start, end)) = block.get(timing).and_then(|line| line.split_once("-->")) else {
            continue;
        };
        let Some(start) = timestamp(start.trim(), is_vtt) else {
            continue;
        };
        let Some(end) = end
            .split_whitespace()
            .next()
            .and_then(|time| timestamp(time, is_vtt))
        else {
            continue;
        };
        if end <= start {
            continue;
        }
        let text = plain_text(&block[timing + 1..].join("\n"));
        if !text.trim().is_empty() {
            cues.push(Cue {
                start,
                end,
                text,
                max_end: end,
            });
        }
    }
    if cues.is_empty() {
        return Err("字幕文件没有可显示的时间段");
    }
    cues.sort_by_key(|cue| cue.start);
    let mut max_end = 0;
    for cue in &mut cues {
        max_end = max_end.max(cue.end);
        cue.max_end = max_end;
    }
    Ok(cues)
}

fn timestamp(value: &str, is_vtt: bool) -> Option<u64> {
    let (clock, fraction) = value.rsplit_once(if is_vtt { '.' } else { ',' })?;
    let (leading, seconds) = clock.rsplit_once(':')?;
    let (hours, minutes) = if let Some((hours, minutes)) = leading.split_once(':') {
        (decimal(hours)?, minutes)
    } else if is_vtt {
        (0, leading)
    } else {
        return None;
    };
    let minutes = decimal(minutes)?;
    let seconds = decimal(seconds)?;
    if fraction.len() != 3 || minutes >= 60 || seconds >= 60 {
        return None;
    }
    hours
        .checked_mul(3_600_000)?
        .checked_add(minutes * 60_000 + seconds * 1000 + decimal(fraction)?)
}

fn decimal(value: &str) -> Option<u64> {
    value
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
}

fn plain_text(text: &str) -> String {
    let mut text = text;
    let mut output = String::new();
    while let Some((before, rest)) = text.split_once('<') {
        output.push_str(before);
        let Some((tag, after)) = rest.split_once('>') else {
            output.push('<');
            text = rest;
            break;
        };
        let name = tag
            .trim_start_matches('/')
            .split(['.', ' ', '\t'])
            .next()
            .unwrap_or_default();
        if matches!(
            name,
            "b" | "i" | "u" | "font" | "c" | "v" | "lang" | "ruby" | "rt" | "br"
        ) || timestamp(tag, true).is_some()
        {
            if name == "br" {
                output.push('\n');
            }
            text = after;
        } else {
            output.push('<');
            text = rest;
        }
    }
    output.push_str(text);
    output
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&lrm;", "\u{200e}")
        .replace("&rlm;", "\u{200f}")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeks_across_overlapping_and_out_of_order_cues() {
        let cues = parse("2\r\n00:00:03,000 --> 00:00:04,000\r\n后\r\n\r\n1\r\n00:00:01,000 --> 00:00:06,000\r\n<i>前</i>\r\n第二行\r\n", false).unwrap();
        let track = Track {
            name: String::new(),
            cues,
            bitmap: None,
            styled: None,
        };
        assert_eq!(track.at(3.0), "前\n第二行\n后");
        assert_eq!(track.at(4.0), "前\n第二行");
        assert_eq!(track.at(0.99), "");
        assert_eq!(track.at(1.0), "前\n第二行");
        assert_eq!(track.at(6.0), "");
    }

    #[test]
    fn vtt_keeps_text_and_rejects_invalid_cues() {
        let input = "WEBVTT\n\nNOTE comment\nanything\n\nid\n01:03.000 --> 01:04.000 align:start\n<v 旁白>中文 &amp; 例子</v>\n";
        let cues = parse(input, true).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (63_000, 64_000));
        assert_eq!(cues[0].text, "中文 & 例子");
        assert!(parse("00:00.000 --> 00:01.000\n缺少文件头", true).is_err());
        assert!(parse("00:00:02,000 --> 00:00:01,000\n无效", false).is_err());
    }

    #[test]
    fn chinese_encodings() {
        assert_eq!(decode(&[0xd6, 0xd0, 0xce, 0xc4]).unwrap(), "中文");
        assert_eq!(
            decode(&[0xff, 0xfe, 0x2d, 0x4e, 0x87, 0x65]).unwrap(),
            "中文"
        );
        assert_eq!(decode("\u{feff}中文字幕".as_bytes()).unwrap(), "中文字幕");
        assert!(decode(&[0xff, 0xfe, 0x2d]).is_err());
    }
}
