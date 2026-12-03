use crate::model::Work;

fn comparable(value: &str, fold: bool) -> String {
    let value = value.trim().to_lowercase();
    if fold { simplified(&value) } else { value }
}

pub(crate) fn simplified(value: &str) -> String {
    if value.is_ascii() {
        return value.to_owned();
    }
    use windows::{
        Win32::Globalization::{LCMAP_SIMPLIFIED_CHINESE, LCMapStringW},
        core::PWSTR,
    };
    let input: Vec<u16> = value.encode_utf16().collect();
    // zh-CN; the first call asks Windows for the required UTF-16 buffer size.
    let count = unsafe { LCMapStringW(0x0804, LCMAP_SIMPLIFIED_CHINESE, &input, None, 0) };
    if count <= 0 {
        return value.to_owned();
    }
    let mut output = vec![0u16; count as usize];
    let written = unsafe {
        LCMapStringW(
            0x0804,
            LCMAP_SIMPLIFIED_CHINESE,
            &input,
            Some(PWSTR(output.as_mut_ptr())),
            count,
        )
    };
    if written <= 0 {
        value.to_owned()
    } else {
        String::from_utf16_lossy(&output[..written as usize])
    }
}

#[derive(Clone, Default)]
pub struct ResultFilter {
    pub title: String,
    pub source: String,
    pub year: String,
    pub exact: bool,
    pub fold: bool,
    /// 0 keeps relevance, 1 newest first, 2 oldest first.
    pub order: u8,
}

impl ResultFilter {
    pub fn apply(&self, works: &[Work], query: &str) -> Vec<Work> {
        let needle = comparable(
            if self.exact && self.title.trim().is_empty() {
                query
            } else {
                &self.title
            },
            self.fold,
        );
        let source = comparable(&self.source, self.fold);
        let mut visible: Vec<_> = works
            .iter()
            .filter_map(|work| {
                if !self.year.trim().is_empty() && work.year != self.year.trim() {
                    return None;
                }
                if !needle.is_empty() {
                    let title = comparable(&work.title, self.fold);
                    if if self.exact {
                        title != needle
                    } else {
                        !title.contains(&needle)
                    } {
                        return None;
                    }
                }
                if source.is_empty() {
                    return Some(work.clone());
                }
                Work::from_candidates(
                    work.candidates
                        .iter()
                        .filter(|c| {
                            comparable(&c.source_name, self.fold).contains(&source)
                                || comparable(&c.source, self.fold).contains(&source)
                        })
                        .cloned()
                        .collect(),
                )
            })
            .collect();
        if self.order != 0 {
            visible.sort_by_key(|w| {
                let year = w.year.parse::<u16>().ok();
                (
                    year.is_none(),
                    year.map(|y| if self.order == 1 { u16::MAX - y } else { y }),
                )
            });
        }
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn traditional_title_matches_without_rewriting_metadata() {
        let original = Work {
            title: "電視劇".into(),
            ..Default::default()
        };
        let filter = ResultFilter {
            exact: true,
            fold: true,
            ..Default::default()
        };
        assert_eq!(filter.apply(&[original], "电视剧")[0].title, "電視劇");
    }
}
