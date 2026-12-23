//! 版本号比较（semver 风格，够用就好）
//!
//! 能处理：v 前缀、2.2.12、3.3.0.0（四段）、0.3.0-rc.4（预发布）、+build。

use std::cmp::Ordering;

fn split(v: &str) -> (Vec<u64>, Vec<String>) {
    let s = v.trim().trim_start_matches(['v', 'V']).trim();
    let s = s.split('+').next().unwrap_or(s); // 去掉 build metadata
    let (core, pre) = match s.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let nums = core
        .split('.')
        .map(|p| {
            // 容忍数字段尾巴上的杂物：20.0.0.23(SP1C233) 的第 4 段按 23 算
            let d: String = p.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
            d.parse::<u64>().unwrap_or(0)
        })
        .collect();
    let pre = pre
        .map(|p| p.split('.').map(|x| x.to_lowercase()).collect())
        .unwrap_or_default();
    (nums, pre)
}

/// 比较两个版本号；解析不了就当 0。
pub fn compare(a: &str, b: &str) -> Ordering {
    let (an, ap) = split(a);
    let (bn, bp) = split(b);

    let n = an.len().max(bn.len());
    for i in 0..n {
        let x = an.get(i).copied().unwrap_or(0);
        let y = bn.get(i).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }

    // 核心相同：无预发布 > 有预发布
    match (ap.is_empty(), bp.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for i in 0..ap.len().max(bp.len()) {
                match (ap.get(i), bp.get(i)) {
                    (None, None) => break,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let xn = x.parse::<u64>().ok();
                        let yn = y.parse::<u64>().ok();
                        match (xn, yn) {
                            (Some(xn), Some(yn)) => {
                                if xn != yn {
                                    return xn.cmp(&yn);
                                }
                            }
                            (Some(_), None) => return Ordering::Less, // 数字 < 字符串
                            (None, Some(_)) => return Ordering::Greater,
                            (None, None) => {
                                if x != y {
                                    return x.cmp(y);
                                }
                            }
                        }
                    }
                }
            }
            Ordering::Equal
        }
    }
}

/// latest 是否比 local 新（相等/更旧都返回 false）
pub fn is_newer(latest: &str, local: &str) -> bool {
    compare(latest, local) == Ordering::Greater
}

/// 是不是预发布版本（0.14.2-rc.1 这种带 `-xxx` 尾巴的）
pub fn has_prerelease(v: &str) -> bool {
    !split(v).1.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic() {
        assert!(is_newer("2.2.12", "2.2.10"));
        assert!(is_newer("v0.14.1", "0.14.0"));
        assert!(is_newer("3.4.0", "3.3.0.0"));
        assert!(!is_newer("0.14.1", "0.14.1"));
        assert!(!is_newer("1.1.6", "1.1.6"));
        assert!(!is_newer("2.2.10", "2.2.12"));
    }

    #[test]
    fn suffix_in_last_part() {
        // 注册表里的版本号常带后缀（SP2C233 这种）
        assert!(is_newer("5.5.1.104", "5.5.1.92(SP2C233)"));
        assert!(!is_newer("20.0.0.23", "20.0.0.23(SP1C233)"));
        assert!(is_newer("6.0.13.5", "6.0.13.3"));
    }

    #[test]
    fn prerelease() {
        // 0.14.2-rc.1 是预发布，小于 0.14.2
        assert!(!is_newer("0.14.2-rc.1", "0.14.2"));
        assert!(is_newer("0.14.2", "0.14.2-rc.1"));
        assert!(is_newer("0.3.0-rc.5", "0.3.0-rc.4"));
        assert!(!is_newer("0.3.0-rc.4", "0.3.0-rc.4"));
        assert!(has_prerelease("0.3.0-rc.4"));
        assert!(!has_prerelease("3.4.0"));
        assert!(!has_prerelease("20.0.0.23(SP1C233)"));
    }
}