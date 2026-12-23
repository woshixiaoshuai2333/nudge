//! 调 `winget list` 并把它那张固定宽度的表解析成结构化数据。
//!
//! 注意：winget 是按「终端显示宽度」对齐的（中日韩字符占 2 列），
//! 所以切列的时候不能按字符数，要按显示宽度。

use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WingetRow {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
    pub source: String,
    /// 小图标（PNG data URL）；scan 时按名字去注册表里对出来的，没对上就是空串
    pub icon: String,
}

impl WingetRow {
    /// ARP 行（Source 为空，Id 形如 `ARP\Machine\X64\...`）
    pub fn is_arp(&self) -> bool {
        self.id.starts_with("ARP\\")
    }
}

pub fn list() -> Result<Vec<WingetRow>, String> {
    // 调试/离线测试用：环境变量 NUDGE_WINGET_FILE 指向一份 `winget list` 的输出文件时，
    // 直接解析那份文件，不真跑 winget（沙箱里 winget 跑不起来时靠它看真实名单）
    if let Ok(p) = std::env::var("NUDGE_WINGET_FILE") {
        let p = p.trim();
        if !p.is_empty() {
            let text = std::fs::read_to_string(p)
                .map_err(|e| format!("读不到 NUDGE_WINGET_FILE（{p}）：{e}"))?;
            let rows = parse(&text);
            if rows.is_empty() {
                return Err("NUDGE_WINGET_FILE 里没解析到任何软件".to_string());
            }
            return Ok(rows);
        }
    }

    let out = Command::new("winget")
        .args([
            "list",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("无法运行 winget：{e}"))?;

    if !out.status.success() {
        let code = out.status.code().unwrap_or(-1);
        return Err(format!("winget 退出码 {code}"));
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let rows = parse(&text);
    if rows.is_empty() {
        return Err("winget list 的输出里没有解析到任何软件".to_string());
    }
    Ok(rows)
}

/// 中日韩全角字符占 2 列
fn display_width(c: char) -> usize {
    let x = c as u32;
    if (0x1100..=0x115F).contains(&x)
        || ((0x2E80..=0xA4CF).contains(&x) && x != 0x303F)
        || (0xAC00..=0xD7A3).contains(&x)
        || (0xF900..=0xFAFF).contains(&x)
        || (0xFE30..=0xFE4F).contains(&x)
        || (0xFF00..=0xFF60).contains(&x)
        || (0xFFE0..=0xFFE6).contains(&x)
    {
        2
    } else {
        1
    }
}

fn col_start(header: &str, key: &str) -> usize {
    header
        .find(key)
        .map(|b| header[..b].chars().map(display_width).sum())
        .unwrap_or(usize::MAX)
}

/// 是不是表头行：winget 的输出会跟着系统语言走（英文 Name/Version/Source、中文 名称/版本/源）
fn is_header(line: &str) -> bool {
    (line.contains("Name") && line.contains("Version") && line.contains("Source"))
        || (line.contains("名称") && line.contains("版本") && line.contains("源"))
}

/// 把 winget list 的整段文本解析成行
pub fn parse(text: &str) -> Vec<WingetRow> {
    let mut lines = text.lines();

    // 找表头（本地化时表头可能不是英文，那就找包含 Version + Source 的一行）
    let header = loop {
        match lines.next() {
            Some(l) if is_header(l) => break l,
            Some(_) => continue,
            None => return Vec::new(),
        }
    };

    // 中文版表头：名称 / ID / 版本 / 可用 / 源（winget 1.29.380 起跟随系统语言）
    let zh = header.contains("名称");
    let id_key = if header.contains("ID") { "ID" } else { "Id" };
    let (ver_key, avail_key, src_key) = if zh {
        ("版本", "可用", "源")
    } else {
        ("Version", "Available", "Source")
    };
    let bounds = [
        col_start(header, id_key),
        col_start(header, ver_key),
        col_start(header, avail_key),
        col_start(header, src_key),
    ];
    if bounds.iter().any(|&b| b == usize::MAX) {
        return Vec::new();
    }

    let mut rows = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with("Name") {
            continue;
        }

        // 按显示宽度切成 5 列：Name / Id / Version / Available / Source
        let mut cells: [String; 5] = Default::default();
        let mut col = 0usize;
        let mut ci = 0usize;
        for ch in line.chars() {
            while ci < 4 && col >= bounds[ci] {
                ci += 1;
            }
            cells[ci].push(ch);
            col += display_width(ch);
        }

        let name = cells[0].trim().to_string();
        if name.is_empty() {
            continue;
        }

        rows.push(WingetRow {
            name,
            id: cells[1].trim().to_string(),
            version: cells[2].trim().to_string(),
            available: cells[3].trim().to_string(),
            source: cells[4].trim().to_string(),
            icon: String::new(),
        });
    }

    rows
}

/// 去 ANSI 转义序列 + 去掉 \r（winget 的进度条会刷 \r）
fn clean_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            // ESC [ ... 字母 结束
            if it.peek() == Some(&'[') {
                it.next();
                while let Some(&n) = it.peek() {
                    it.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeOutcome {
    pub id: String,
    pub ok: bool,
    pub code: i32,
    pub output: String,
    /// winget 报了错，但失败后复检发现新版其实已经装上了（按成功算）
    pub verified: bool,
}

/// 真·升级一个 winget 包。`silent` 来自设置页「静默升级」（默认开）。阻塞调用，放 blocking 线程里跑。
pub fn upgrade(id: &str, silent: bool) -> UpgradeOutcome {
    let mut args: Vec<&str> = vec!["upgrade", "--id", id, "--exact"];
    if silent {
        args.push("--silent");
    }
    args.extend([
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]);
    let res = Command::new("winget")
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let outcome = match res {
        Ok(o) => {
            let code = o.status.code().unwrap_or(-1);
            let mut text = String::from_utf8_lossy(&o.stdout).to_string();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                text.push('\n');
                text.push_str(&err);
            }
            UpgradeOutcome {
                id: id.to_string(),
                ok: code == 0,
                code,
                output: clean_ansi(&text).trim().to_string(),
                verified: false,
            }
        }
        Err(e) => UpgradeOutcome {
            id: id.to_string(),
            ok: false,
            code: -1,
            output: format!("无法运行 winget：{e}"),
            verified: false,
        },
    };

    if outcome.ok || outcome.code == -1 {
        return outcome;
    }

    // winget 有时「安装器报错了，但其实新版已经装上」——比如 Windows App Runtime 的安装器被占用
    // 报 0x80073D02，winget 记成失败，可新版本已经落地。失败后再看一眼 winget list：
    // 这个包要是已经没有可更新的版本了，就按成功算（verified = true）。
    if let Ok(rows) = list() {
        let mine: Vec<&WingetRow> = rows.iter().filter(|r| r.id == id).collect();
        if !mine.is_empty() && mine.iter().all(|r| r.available.is_empty()) {
            return UpgradeOutcome {
                ok: true,
                verified: true,
                ..outcome
            };
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(s: &str, width: usize) -> String {
        let mut out = s.to_string();
        let mut w: usize = s.chars().map(display_width).sum();
        while w < width {
            out.push(' ');
            w += 1;
        }
        out
    }

    fn mk_row(name: &str, id: &str, ver: &str, avail: &str, src: &str) -> String {
        format!(
            "{}{}{}{}{}",
            fit(name, 63),
            fit(id, 88),
            fit(ver, 19),
            fit(avail, 16),
            src
        )
    }

    #[test]
    fn parses_ascii_and_cjk_rows() {
        // 和 winget 真实输出一样的表头（列起点：Id=63, Version=151, Available=170, Source=186）
        let header = "Name                                                           Id                                                                                      Version            Available       Source";
        let sample = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n",
            header,
            "-".repeat(192),
            mk_row("Git", "Git.Git", "2.56.0.4", "2.56.1.2", "winget"),
            mk_row("Arke", "ARP\\User\\X64\\{3593FF9D-559F-4CAF-98F5-21A310C846D4}_is1", "0.14.1", "", ""),
            mk_row("群聊月报机(完整版) 1.1.6", "ARP\\User\\X64\\{8F3C2A71-4D5B-4E9A-9C21-7B6E0D4A5F13}_is1", "1.1.6", "", ""),
            mk_row("说吧!", "ARP\\User\\X64\\说吧!", "2.2.10", "", ""),
        );

        let rows = parse(&sample);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].name, "Git");
        assert_eq!(rows[0].id, "Git.Git");
        assert_eq!(rows[0].version, "2.56.0.4");
        assert_eq!(rows[0].available, "2.56.1.2");
        assert_eq!(rows[0].source, "winget");
        assert_eq!(rows[2].name, "群聊月报机(完整版) 1.1.6");
        assert_eq!(rows[2].version, "1.1.6");
        assert!(rows[2].available.is_empty());
        assert_eq!(rows[3].name, "说吧!");
        assert_eq!(rows[3].version, "2.2.10");
    }

    #[test]
    fn parses_chinese_header() {
        // winget 1.29.380 起的中文输出（本机实测）：名称 / ID / 版本 / 可用 / 源
        let header = format!(
            "{}{}{}{}{}",
            fit("名称", 63),
            fit("ID", 88),
            fit("版本", 19),
            fit("可用", 16),
            "源"
        );
        let sample = format!(
            "{}\n{}\n{}\n{}\n{}\n",
            header,
            "-".repeat(192),
            mk_row("App Installer", "Microsoft.AppInstaller", "1.29.379.0", "1.29.380.0", "winget"),
            mk_row("Argus", "Ray-lea.Argus", "0.9.2", "", "winget"),
            mk_row(
                "群聊月报机(完整版) 1.1.6",
                "ARP\\User\\X64\\{8F3C2A71-4D5B-4E9A-9C21-7B6E0D4A5F13}_is1",
                "1.1.6",
                "",
                ""
            ),
        );

        let rows = parse(&sample);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "App Installer");
        assert_eq!(rows[0].id, "Microsoft.AppInstaller");
        assert_eq!(rows[0].version, "1.29.379.0");
        assert_eq!(rows[0].available, "1.29.380.0");
        assert_eq!(rows[0].source, "winget");
        assert_eq!(rows[1].available, "");
        assert_eq!(rows[2].name, "群聊月报机(完整版) 1.1.6");
        assert_eq!(rows[2].version, "1.1.6");
    }
}