use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Filter {
    pub rules: Vec<Rule>,
    pub include_only: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub pattern: String,
    pub regex: bool,
    pub enabled: bool,
}
impl Filter {
    pub fn add(&mut self, pattern: &str, regex: bool) -> Result<(), String> {
        let pattern = pattern.trim();
        if pattern.is_empty() || pattern.len() > 512 || self.rules.len() >= 64 {
            return Err("请输入规则（最多 512 字节、64 条）".into());
        }
        if regex {
            Regex::new(pattern).map_err(|e| format!("正则表达式无效：{e}"))?;
        }
        if self
            .rules
            .iter()
            .any(|r| r.pattern == pattern && r.regex == regex)
        {
            return Err("已经有相同的规则".into());
        }
        self.rules.push(Rule {
            pattern: pattern.into(),
            regex,
            enabled: true,
        });
        Ok(())
    }
    pub fn matcher(&self) -> impl Fn(&str) -> bool + '_ {
        let rules = self
            .rules
            .iter()
            .filter(|r| r.enabled)
            .filter_map(|r| {
                if r.regex {
                    Regex::new(&r.pattern).ok().map(|re| (None, Some(re)))
                } else {
                    Some((Some(r.pattern.as_str()), None))
                }
            })
            .collect::<Vec<_>>();
        move |title| {
            rules.is_empty()
                || rules.iter().any(|(txt, re)| {
                    txt.is_some_and(|s| title.contains(s))
                        || re.as_ref().is_some_and(|re| re.is_match(title))
                }) == self.include_only
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_indices_are_original_and_disabled_rules_do_not_hide_everything() {
        let mut f = Filter::default();
        f.add("花絮", false).unwrap();
        assert!(f.add("[", true).is_err());
        let titles = ["第1集", "花絮1", "第2集", "预告片"];
        f.add("^预告", true).unwrap();
        let indices = |f: &Filter| {
            let show = f.matcher();
            titles
                .iter()
                .enumerate()
                .filter(|(_, t)| show(t))
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        assert_eq!(indices(&f), [0, 2]);
        f.include_only = true;
        assert_eq!(indices(&f), [1, 3]);
        f.rules.iter_mut().for_each(|r| r.enabled = false);
        assert_eq!(indices(&f), [0, 1, 2, 3]);
    }
}
